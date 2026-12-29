// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, engine, mountHook, settle } from './testing/dom';
import { board as makeBoard, lane as makeLane, prItem, session as makeSession } from './testing/fixtures';
import type { Pins } from './pins';
import type { PrItem } from './types';
import { useBoardLists } from './useBoardLists';
import { useTeammates, useTeammateReveal } from './useTeammates';

const pins: Pins = { keys: [], set: new Set(), toggle: () => {}, move: () => {}, place: () => {}, remove: () => {}, pinAll: () => {} };
const own = makeSession({ key: 'claude:claude:own', title: 'Mine', lastActivity: 90_000 });
const theirs = makeSession({ key: 'team:r1:laptop:s1', title: 'Theirs', account: '', lastActivity: 95_000 });
const teamLane = makeLane({ id: 'team:r1:laptop:w1', path: '', project: 'Northwind', sessions: [theirs], teammate: { name: 'Sam', person: 'sam', room: 'r1', owner: 'laptop', offline: false } });
const board = makeBoard({ lanes: [makeLane({ id: '/Users/me/projects/northwind', project: 'Northwind', sessions: [own] })] });

afterEach(() => {
  localStorage.clear();
  vi.useRealTimers();
});

function useLists(prs: PrItem[] = []) {
  return useBoardLists({
    board: prs.length > 0 ? { ...board, prs } : board, deviceLanes: [], devices: null, deviceFilter: [], project: 'Northwind', loading: false, cutoff: 0, since: '', now: 100_000, query: '',
    said: new Map(), filter: [], sessionPins: pins, helpersShown: new Set(), lanePins: pins, prPins: pins, sessionSort: 'status', sessionStarted: 'apart',
    sessionGroup: 'none', groupOrders: { project: [], repo: [], worktree: [], bot: [] }, botListing: { order: [], shown: 'active' }, openGroups: new Set(),
    prGroup: 'none', openPrGroups: new Set(), todoGroup: 'none', openTodoGroups: new Set(), prSort: 'status', prTab: 'all', todoSort: 'status',
    showArchived: false, sectionFolded: () => false, showDonePrs: false, todos: [], labels: [], facets: {}, showDoneTodos: false, showArchivedTodos: false,
    shownBoard: null, columnOpen: () => true, archived: { items: [], total: 0, hydrated: [] }, teamShown: true,
  });
}

describe('teammates beside your sessions', () => {
  it('lists only a teammate’s in Sessions when only they are picked, and leaves the other views yours', async () => {
    localStorage.setItem('codealong.session-whose', JSON.stringify(['sam']));
    engine.answer('team_lanes', { people: [{ person: 'sam', name: 'Sam' }], lanes: [teamLane], prs: {} });
    const hook = mountHook(() => useLists());
    await settle();
    const listed = hook.current.sessionRows.flatMap((r) => (r.kind === 'agent' ? [r.session.key] : []));
    expect(listed).toEqual([theirs.key]);
    // The boards go by your own sessions, whoever Sessions lists.
    const cards = [...hook.current.subjects.keys()].join(' ');
    expect(cards).toContain(own.key);
    expect(cards).not.toContain(theirs.key);
  });

  it('lists a teammate’s session on the PR it worked on, though Sessions lists yours alone', async () => {
    const prs = [prItem({ key: 'Northwind/Shop#7', repoSlug: 'Northwind/Shop', number: 7, project: 'Northwind', lanes: [], sessions: [] })];
    engine.answer('team_lanes', { people: [{ person: 'sam', name: 'Sam' }], lanes: [teamLane], prs: { 'northwind/shop#7': [{ key: theirs.key, lane: teamLane.id, pushes: 0 }] } });
    const hook = mountHook(() => useLists(prs));
    await settle();
    expect(hook.current.prRows.map((r) => r.sessions.map((x) => [x.lane.teammate?.name, x.session.key]))).toEqual([[['Sam', theirs.key]]]);
    expect(hook.current.sessionRows.flatMap((r) => (r.kind === 'agent' ? [r.session.key] : []))).toEqual([own.key]);
  });

  it('starts on yours alone', async () => {
    engine.answer('team_lanes', { people: [{ person: 'sam', name: 'Sam' }], lanes: [teamLane], prs: {} });
    const hook = mountHook(() => useLists());
    await settle();
    expect(hook.current.sessionRows.flatMap((r) => (r.kind === 'agent' ? [r.session.key] : []))).toEqual([own.key]);
  });

  it('says so when a teammate’s session asked for is never listed', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    engine.answer('team_lanes', { people: [{ person: 'sam', name: 'Sam' }], lanes: [teamLane], prs: {} });
    const report = vi.fn();
    const select = vi.fn();
    const hook = mountHook(() => {
      const team = useTeammates('Northwind', true, false);
      useTeammateReveal(team, { age: 'all', setAge: () => {}, setHelpersShownList: () => {}, listed: [], select, report });
      return team;
    });
    await act(async () => {});
    act(() => hook.current.reveal('team:r1:laptop:gone'));
    await act(async () => { await vi.advanceTimersByTimeAsync(16_000); });
    expect(select).not.toHaveBeenCalled();
    expect(report).toHaveBeenCalledWith(expect.stringContaining('can’t be shown'));
    expect(hook.current.pending).toBeNull();
  });

  it('picks its person and selects its row once it’s listed', async () => {
    engine.answer('team_lanes', { people: [{ person: 'sam', name: 'Sam' }], lanes: [teamLane], prs: {} });
    const select = vi.fn();
    const row = `${teamLane.id}::${theirs.key}`;
    const hook = mountHook((listed: { key: string }[]) => {
      const team = useTeammates('Northwind', true, false);
      useTeammateReveal(team, { age: 'all', setAge: () => {}, setHelpersShownList: () => {}, listed, select, report: () => {} });
      return team;
    }, [] as { key: string }[]);
    await settle();
    act(() => hook.current.reveal(theirs.key));
    await settle();
    expect(hook.current.picked).toEqual(['mine', 'sam']);
    // Not before Sessions lists its row.
    expect(select).not.toHaveBeenCalled();
    hook.rerender([{ key: row }]);
    await settle();
    expect(select).toHaveBeenCalledWith(row);
    expect(hook.current.pending).toBeNull();
  });
});
