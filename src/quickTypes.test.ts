import { describe, expect, it } from 'vitest';
import type { BoardDoc } from './boards/model';
import { ALL_PROJECTS, CHATS } from './quick';
import { EARLIER, findOthers, ofType, typeList, type QuickType, type TypedFrom } from './quickTypes';
import type { Row } from './quickRows';
import { blankSchedule } from './schedules';
import * as fx from './testing/fixtures';
import type { DashListed, ScheduleItem, Session } from './types';

const NOW = fx.NOW;
const HOUR = 3600e3;
const DAY = 24 * HOUR;
const APP = '/r/northwind/app';
const SITE = '/r/atlas/site';
const OLD = { startedAt: NOW - 5 * DAY, lastActivity: NOW - 5 * DAY, statusSince: NOW - 5 * DAY } as const;

const schedule = (over: Partial<ScheduleItem>): ScheduleItem => ({ ...blankSchedule(APP), whenWords: 'Weekdays at 9:00', runs: [], asked: 0, ...over }) as ScheduleItem;
const dash = (over: Partial<DashListed>): DashListed => ({ id: 'd-1', name: 'Security', project: 'Northwind', pinned: false, updatedAt: NOW, sections: 1, flagged: 0, stale: 0, ...over });
const doc = (over: Partial<BoardDoc>): BoardDoc => ({ id: 'b-1', name: 'This week', project: 'Northwind', rule: null, added: [], removed: [], ...over });
const triageBot = { id: 'b-triage', slug: 'triage', name: 'Triage', n: 3, current: true } as Session['bot'];

function from(over: Partial<TypedFrom> = {}, sessions: Session[] = []): TypedFrom {
  const board = fx.board({
    lanes: [
      fx.lane({
        id: APP,
        path: APP,
        project: 'Northwind',
        repo: 'app',
        sessions: [
          fx.session({ key: 's-old', title: 'Old', status: 'idle', ...OLD }),
          fx.session({ key: 's-works', title: 'Works', status: 'working', live: true, startedAt: NOW - HOUR }),
          fx.session({ key: 's-needs', title: 'Needs', status: 'needs', startedAt: NOW - HOUR }),
          fx.session({ key: 's-today', title: 'Today', status: 'idle', startedAt: NOW - HOUR }),
          fx.session({ key: 's-helper', title: 'Helper', status: 'idle', helper: 's-needs' as never }),
          fx.session({ key: 's-gone', title: 'Gone', status: 'idle', archived: true }),
          fx.session({ key: 's-triage', title: 'Triage', status: 'unread', bot: triageBot, startedAt: NOW - HOUR }),
          ...sessions,
        ],
      }),
      fx.lane({ id: SITE, path: SITE, project: 'Atlas', repo: 'site', sessions: [fx.session({ key: 's-atlas', title: 'Atlas’s', status: 'idle', startedAt: NOW - HOUR })] }),
    ],
    bots: [fx.bot({ id: 'b-triage', slug: 'triage', name: 'Triage', project: 'Northwind', session: 's-triage' }), fx.bot({ id: 'b-notes', slug: 'notes', name: 'Notes', project: 'Atlas' })],
    prs: [
      fx.prItem({ key: 'p-draft', number: 1, project: 'Northwind', state: 'draft', updatedAt: NOW }),
      fx.prItem({ key: 'p-review', number: 2, project: 'Northwind', reviewRequested: true }),
      fx.prItem({ key: 'p-merged', number: 3, project: 'Northwind', state: 'merged' }),
      fx.prItem({ key: 'p-atlas', number: 4, project: 'Atlas' }),
    ],
    todos: [
      fx.todo({ id: 't-doing', title: 'Doing', project: 'Northwind', status: 'in-progress' }),
      fx.todo({ id: 't-waits', title: 'Waits', project: 'Northwind', waiting: { since: NOW, note: 'the vendor' } as never }),
      fx.todo({ id: 't-ready', title: 'Ready', project: 'Northwind' }),
      fx.todo({ id: 't-done', title: 'Done', project: 'Northwind', status: 'done' }),
      fx.todo({ id: 't-atlas', title: 'Atlas’s', project: 'Atlas' }),
    ],
    schedules: [
      schedule({ id: 'x-paused', name: 'Nightly crawl', paused: true, nextAt: NOW + HOUR }),
      schedule({ id: 'x-later', name: 'Release notes', nextAt: NOW + 2 * DAY }),
      schedule({ id: 'x-soon', name: 'Morning triage', nextAt: NOW + HOUR, runs: [{ at: NOW - DAY, why: '9:00', outcome: 'failed', said: 'No room' }] as never }),
      schedule({ id: 'x-over', name: 'Once', finished: NOW - DAY }),
    ],
  });
  return { board, devices: null, lanes: board.lanes, dashboards: [dash({}), dash({ id: 'd-2', name: 'Release health', updatedAt: NOW - HOUR, flagged: 2, stale: 1 }), dash({ id: 'd-3', name: 'Importer', project: 'Atlas' })], boards: [doc({}), doc({ id: 'b-2', name: 'Release week', project: 'Atlas' })], ...over };
}

const listed = (type: QuickType, project = 'Northwind', on = from()) => typeList(type, on, project, NOW).rows.map((r) => `${r.group} ${r.key}`);

describe('all there is of a type', () => {
  it('is its sessions by what they wait for and then by day, without the bots’, helpers and archived ones', () => {
    expect(listed('sessions')).toEqual(['needs s-needs', 'working s-works', 'recent s-today', 'earlier s-old']);
    expect(listed('sessions', 'Atlas')).toEqual(['recent s-atlas']);
  });
  it('lists only so many of the older sessions, and says how many there are', () => {
    const many = Array.from({ length: EARLIER + 5 }, (_, i) => fx.session({ key: `s-many-${i}`, status: 'idle', ...OLD }));
    const list = typeList('sessions', from({}, many), 'Northwind', NOW);
    expect([list.rows.filter((r) => r.group === 'earlier').length, list.counts.earlier, list.total]).toEqual([EARLIER, EARLIER + 6, EARLIER + 9]);
  });
  it('is its bots, by their sessions, the ones with none last, and every one on General chat', () => {
    expect(listed('bots')).toEqual(['unread s-triage']);
    expect(listed('bots', ALL_PROJECTS)).toEqual(['unread s-triage', 'idle bot:b-notes']);
    expect(listed('bots', CHATS)).toEqual(['unread s-triage', 'idle bot:b-notes']);
  });
  it('is its open PRs, the ones that wait on you first', () => {
    expect(listed('prs')).toEqual(['reviews p-review', 'openPrs pr:p-draft']);
  });
  it('is its todos that aren’t done, the ones ready to start first', () => {
    expect(listed('todos')).toEqual(['ready todo:t-ready', 'inProgress todo:t-doing', 'waiting todo:t-waits']);
  });
  it('is its schedules still to run, the next first and the paused after, saying what’s wrong with one', () => {
    expect(listed('schedules')).toEqual(['next schedule:x-soon', 'next schedule:x-later', 'paused schedule:x-paused']);
    const [soon, later] = typeList('schedules', from(), 'Northwind', NOW).rows;
    expect([soon, later].map((r) => r.kind === 'schedule' && r.why)).toEqual(['Weekdays at 9:00 · Last run failed', 'Weekdays at 9:00 · New session in app on Auto']);
  });
  it('is its dashboards, the last written first, saying what’s flagged in one, and its boards', () => {
    expect(listed('dashboards')).toEqual(['dashboards dashboard:d-1', 'dashboards dashboard:d-2']);
    expect(typeList('dashboards', from(), 'Northwind', NOW).rows.map((r) => r.kind === 'dashboard' && r.why)).toEqual(['', '2 flagged for you · 1 out of date']);
    expect(listed('boards')).toEqual(['boards board:b-1']);
    expect(listed('boards', ALL_PROJECTS)).toEqual(['boards board:b-2', 'boards board:b-1']);
  });
});

describe('what’s typed', () => {
  it('finds schedules, dashboards and boards of the project, by name first, and none that’s over', () => {
    const found = (q: string, project = ALL_PROJECTS) => findOthers(from(), project, q).map((r) => `${r.group} ${r.key}`);
    expect(found('release')).toEqual(['schedules schedule:x-later', 'dashboards dashboard:d-2', 'boards board:b-2']);
    expect(found('release', 'Northwind')).toEqual(['schedules schedule:x-later', 'dashboards dashboard:d-2']);
    expect(found('triage')).toEqual(['schedules schedule:x-soon']);
    expect(found('nightly')).toEqual(['schedules schedule:x-paused']);
    expect([found('once'), found('  ')]).toEqual([[], []]);
  });
  it('keeps to the type picked, a bot’s session being its bot', () => {
    const { board } = from();
    const [lane] = board.lanes;
    const session = (key: string) => ({ kind: 'session', key, group: 'found', lane, session: lane.sessions.find((s) => s.key === key)!, marks: [] }) as Row;
    const all: Row[] = [session('s-needs'), session('s-triage'), { kind: 'sendto', key: 'sendto', group: 'suggested', count: 2 }, ...findOthers(from(), ALL_PROJECTS, 'release')];
    const keys = (type: QuickType | null) => ofType(all, type).map((r) => r.key);
    expect(keys(null)).toHaveLength(all.length);
    expect(keys('sessions')).toEqual(['s-needs', 'sendto']);
    expect(keys('bots')).toEqual(['s-triage']);
    expect(keys('dashboards')).toEqual(['dashboard:d-2']);
    expect(keys('todos')).toEqual([]);
  });
});
