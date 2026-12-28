import { describe, expect, it } from 'vitest';
import { dueWants, queueFoot, queueListed, queueSections, queueWants, quickReply } from './queueView';
import { ALL_PROJECTS, WINDOW_READS, projectCounts } from './quick';
import { bot } from './testing/fixtures';
import { listedStatus, waitsOnYou } from './lanes';
import type { Board, Lane, PrItem, Session, Todo } from './types';

const NOW = new Date(2026, 10, 3, 15, 0).getTime();
const HOUR = 3600e3;

const session = (key: string, over: Partial<Session> = {}): Session => ({ key, title: key, status: 'idle', lastActivity: NOW, archived: false, account: 'claude', ...over }) as Session;
const lane = (project: string, sessions: Session[]): Lane => ({ id: `/r/${project}`, project, callsign: project.toLowerCase(), sessions }) as unknown as Lane;
const board = (lanes: Lane[], over: Partial<Board> = {}): Board => ({ lanes, prs: [], todos: [], ...over }) as unknown as Board;
const raised = { at: NOW, note: null } as unknown as Session['raised'];

describe('the Queue page', () => {
  it('lists every kind under its heading, in the queue’s order', () => {
    const b = board(
      [
        lane('Northwind', [
          session('done', { status: 'unread', statusSince: NOW - HOUR }),
          session('asks', { status: 'needs', asks: true, statusSince: NOW - HOUR }),
          session('failed', { status: 'error', statusSince: NOW - 2 * HOUR }),
          session('first', { status: 'unread', statusSince: NOW, raised }),
          session('busy', { status: 'working', statusSince: NOW }),
        ]),
      ],
      { todoQueue: { due: [{ id: 't-1', title: 'Renew the certificate', project: 'Northwind', callsign: null, due: '2026-11-03', since: NOW, order: 0 }], ready: [] } },
    );
    const { waiting, rows } = queueListed(b, ALL_PROJECTS);
    expect(waiting).toBe(5);
    expect(queueSections(rows).map((s) => [s.label, s.rows.map((r) => r.key)])).toEqual([
      ['Ahead of the rest', ['first']],
      ['Needs you', ['failed', 'asks']],
      ['Due', ['todo:t-1']],
      ['Your turn', ['done']],
    ]);
  });

  it('queues a working bot once for all its open questions and keeps its turn running', () => {
    const askedAt = NOW - 2 * HOUR;
    const mark = { id: 'b-watch', n: 4, name: 'Watch', slug: 'watch', current: true, askedAt };
    const busy = session('watch', { status: 'working', statusSince: NOW, bot: mark, detail: 'Building', quiet: true });
    const question = (question: string) => ({ question, options: [], multiSelect: false });
    const asks = [
      { id: 'one', at: NOW - 3 * HOUR, title: 'Storage', questions: [question('Which disk?'), question('How much?')] },
      { id: 'two', at: askedAt, questions: [question('When to start?')] },
    ];
    const bots = [bot({ session: busy.key, asks })];
    const other = session('later', { status: 'needs', statusSince: NOW - HOUR });
    const b = board([lane('Northwind', [other, busy])], { bots });
    const { waiting, rows } = queueListed(b, ALL_PROJECTS);
    expect([waiting, rows.map((r) => r.key)]).toEqual([2, ['watch', 'later']]);
    expect(queueSections(rows).map((s) => s.label)).toEqual(['Needs you']);
    expect(WINDOW_READS.sinceOf(rows[0])).toBe(askedAt);
    expect(queueWants(busy, bots, NOW)).toBe('3 questions · Storage');
    expect(queueWants(busy, [bot({ asks: asks.slice(1) })], NOW)).toBe('When to start?');
    expect(projectCounts(b, ['Northwind']).Northwind.needs).toBe(2);
    expect(queueFoot(b, ALL_PROJECTS, NOW).working).toBe(0);
    expect([busy.status, busy.statusSince, waitsOnYou(busy)]).toEqual(['working', NOW, false]);
    const held = { ...busy, status: 'needs' as const, need: 'approval' as const, detail: 'Run the build?' };
    expect(queueWants(held, bots, NOW)).toBe('Run the build?');
    expect(listedStatus({ ...busy, bot: { ...mark, current: false } })).toBe('working');
    expect(listedStatus({ ...busy, snoozedUntil: NOW + HOUR })).toBe('working');
    busy.bot = { ...mark, askedAt: undefined };
    expect(queueListed(b, ALL_PROJECTS).rows.map((r) => r.key)).toEqual(['later']);
    expect(queueFoot(b, ALL_PROJECTS, NOW).working).toBe(1);
  });

  it('says when a due todo was due with what it wants, which its row’s age has no room for', () => {
    expect(dueWants('2026-11-01', NOW)).toBe('2 days overdue · nobody is on it');
    expect(dueWants('2026-11-03', NOW)).toBe('Due today · nobody is on it');
    expect(dueWants(null, NOW)).toBe('Nobody is on it');
  });

  it('lists the sessions at work once nothing waits, and counts none of them as waiting', () => {
    const b = board([lane('Northwind', [session('busy', { status: 'working', statusSince: NOW })])]);
    const { waiting, rows } = queueListed(b, ALL_PROJECTS);
    expect([waiting, queueSections(rows).map((s) => s.label)]).toEqual([0, ['Working']]);
  });

  it('offers the first reply suggested, but not to a session at a prompt', () => {
    const suggestions = { replies: ['Yes', 'No'], at: NOW, promptAt: 0 } as unknown as Session['suggestions'];
    expect(quickReply(session('a', { status: 'unread', suggestions }))).toBe('Yes');
    expect(quickReply(session('a', { status: 'needs', asks: true, suggestions }))).toBe('Yes');
    // Sent there, it would turn down the call it waits on.
    expect(quickReply(session('a', { status: 'needs', need: 'approval', suggestions }))).toBeNull();
    expect(quickReply(session('a', { status: 'unread' }))).toBeNull();
  });

  it('counts what isn’t waiting: at work, back later today, and ready to start, of the project shown', () => {
    const snoozed = (key: string, until: number) => session(key, { status: 'unread', snoozedUntil: until });
    const todo = (project: string, until: number) => ({ id: `${project}-${until}`, project, status: 'todo', snoozedUntil: until }) as unknown as Todo;
    const pr = (project: string, until: number) => ({ key: project, project, repoSlug: 'r', snoozedUntil: until, sessions: [], state: 'open' }) as unknown as PrItem;
    const b = board([lane('Northwind', [session('busy', { status: 'working' }), snoozed('today', NOW + HOUR), snoozed('tomorrow', NOW + 12 * HOUR)]), lane('Atlas', [session('there', { status: 'working' })])], {
      todos: [todo('Northwind', NOW + HOUR), todo('Northwind', NOW + 12 * HOUR), { ...todo('Northwind', NOW + HOUR), status: 'done' }],
      prs: [pr('Northwind', NOW + 2 * HOUR), pr('Atlas', NOW + 2 * HOUR)],
      todoQueue: { due: [], ready: ['Northwind', 'Atlas', 'Atlas'].map((project, i) => ({ id: `t-${i}`, title: '', project, callsign: null, due: null, since: NOW, order: i })) },
    });
    expect(queueFoot(b, 'Northwind', NOW)).toEqual({ working: 1, back: { sessions: 1, prs: 1, todos: 1 }, ready: 1 });
    expect(queueFoot(b, ALL_PROJECTS, NOW)).toEqual({ working: 2, back: { sessions: 1, prs: 2, todos: 1 }, ready: 3 });
  });
});
