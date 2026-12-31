import { describe, expect, it } from 'vitest';
import type { PrRow, ReviewRow, SessionRow, TodoRow } from './quick';
import { COMPOSE, deskPin, deskTitle, leadingKey, rowSections, suggestedApart, suggestRows, type MoreRow, type Row, type SendToRow, type SuggestRow } from './quickRows';
import type { Suggestion } from './route';
import type { SkillRow } from './skills';
import * as fx from './testing/fixtures';
import { todoItem } from './todos';
import type { Route } from './types';

// Northwind's app has Kestrel, which needs you, and Wren, whose turn ended.
const KESTREL = 'claude:northwind:kestrel';
const WREN = 'claude:northwind:wren';
const kestrel = fx.session({ key: KESTREL, title: 'Kestrel', status: 'needs', live: true });
const wren = fx.session({ key: WREN, title: 'Wren', status: 'unread' });
const app = fx.lane({ id: '/r/northwind/app', project: 'Northwind', repo: 'app', repoSlug: 'northwind/app', origin: 'main', sessions: [kestrel, wren] });
const board = fx.board({ lanes: [app] });

const sessionRow = (over: Partial<SessionRow> = {}): SessionRow => ({ kind: 'session', key: KESTREL, group: 'needs', lane: app, session: kestrel, marks: [], ...over });
const pr = fx.prItem({ repoSlug: 'northwind/app', number: 12, title: 'Kestrel login' });
const reviewRow: ReviewRow = { kind: 'review', key: pr.key, group: 'reviews', pr, marks: [] };
const prRow: PrRow = { kind: 'pr', key: `pr:${pr.key}`, group: 'prs', pr, marks: [] };
const todo = fx.todo({ id: 't1', title: 'Ship the login' });
const todoRow = (over: Partial<TodoRow> = {}): TodoRow => ({ kind: 'todo', key: 'todo:t1', group: 'todos', item: todoItem(todo, new Map(), new Map(), new Map()), waiting: false, marks: [], ...over });
const suggestRow = (s: Suggestion): SuggestRow => ({ kind: 'suggest', key: s.key, group: 'suggested', s });
const moreRow: MoreRow = { kind: 'more', key: 'more:found', group: 'found', count: 3 };
const sendToRow: SendToRow = { kind: 'sendto', key: 'sendto', group: 'suggested', count: 2 };
const skillRow: SkillRow = { kind: 'skill', key: 'skill:@:deploy', group: 'skills', skill: { name: 'deploy', description: 'Ships what’s merged', typed: true, byModel: false, written: {}, uses: 0, lastUsed: 0 }, lane: null, accounts: ['northwind'], marks: [] };

/** Jev's answer: likeliest, send it to Wren; else start new work in the app. */
const ROUTE: Route = {
  action: 'send',
  actions: [
    ['send', 0.6],
    ['start', 0.4],
  ],
  sessions: [{ id: WREN, p: 0.6 }],
  noSession: 0.4,
  lanes: [{ id: app.id, p: 0.4 }],
  repos: [{ id: 'Northwind/app', p: 0.4 }],
  ownWorktree: 0,
  ownWorktreeAsked: 0,
  habit: { new: 0, of: 0 },
  duplicate: null,
  model: 'jev',
  ms: 5,
  inputTokens: 1,
};

describe('suggestRows', () => {
  it('lists nothing before the board or Jev’s answer is in', () => {
    expect([suggestRows(null, board, false, ''), suggestRows(ROUTE, null, false, '')]).toEqual([[], []]);
  });

  it('makes a row of each of Jev’s suggestions, keyed as the suggestion is, under Suggested', () => {
    const rows = suggestRows(ROUTE, board, false, '');
    expect(rows.length).toBeGreaterThan(1);
    expect(rows.every((r) => r.kind === 'suggest' && r.group === 'suggested' && r.key === r.s.key)).toBe(true);
    expect(rows[0].s).toMatchObject({ kind: 'send', session: { key: WREN } });
    expect(rows.some((r) => r.s.kind === 'start')).toBe(true);
  });

  it('suggests no start while a session would start on another machine, whose worktrees Jev doesn’t know', () => {
    const here = suggestRows(ROUTE, board, false, '');
    const elsewhere = suggestRows(ROUTE, board, true, '');
    expect(elsewhere.map((r) => r.key)).toEqual(here.filter((r) => r.s.kind !== 'start').map((r) => r.key));
    expect(elsewhere.length).toBeLessThan(here.length);
  });

  it('applies per-repo checkout isolation maps to each suggested repo independently', () => {
    const two = fx.board({
      lanes: [
        fx.lane({ id: '/acme/main', project: 'Acme', repo: 'api', callsign: 'api', origin: 'main', reuse: 'open', sessions: [fx.session({ key: 'c:acme-busy', status: 'working', live: true })] }),
        fx.lane({ id: '/acme/wt1', project: 'Acme', repo: 'api', callsign: 'wt1', origin: 'script', reuse: 'free' }),
        fx.lane({ id: '/other/main', project: 'Other', repo: 'web', callsign: 'web', origin: 'main', reuse: 'open', sessions: [fx.session({ key: 'c:busy', status: 'working', live: true })] }),
        fx.lane({ id: '/other/wt1', project: 'Other', repo: 'web', callsign: 'wt1', origin: 'script', reuse: 'free' }),
      ],
    });
    const r: Route = {
      ...ROUTE,
      action: 'start',
      actions: [['start', 1]],
      sessions: [],
      noSession: 1,
      lanes: [{ id: '/acme/main', p: 0.6 }, { id: '/other/main', p: 0.4 }],
      repos: [{ id: 'Acme/api', p: 0.6 }, { id: 'Other/web', p: 0.4 }],
    };
    // Both main checkouts are busy and Acme/api's isolation list includes both main paths while
    // Other/web's is empty, so ignoring isolation or sharing the top repo's list both fail.
    const rows = suggestRows(r, two, false, { 'Acme/api': ['/acme/main', '/other/main'], 'Other/web': [] });
    expect(rows[0].s).toMatchObject({ kind: 'start', lane: { id: '/acme/main' } });
    expect(rows[1].s).toMatchObject({ kind: 'start', lane: { id: '/other/wt1' } });
  });
});

const send: Suggestion = { kind: 'send', key: 'send:wren', lane: app, session: wren, p: 0.6 };
const open: Suggestion = { kind: 'open', key: 'open:kestrel', lane: app, session: kestrel, p: 0.3 };
const start: Suggestion = { kind: 'start', key: 'start:app', lane: app, newWorktree: false, p: 0.4 };
const save: Suggestion = { kind: 'todo', key: 'todo:app', lane: app, p: 0.1 };

describe('Jev’s suggestions in their groups', () => {
  const find: Suggestion = { ...open, key: 'open:wren', session: wren };
  const all = [send, open, find, start, save].map(suggestRow);
  const keys = (apart: ReturnType<typeof suggestedApart>) => Object.fromEntries(Object.entries(apart).map(([group, rows]) => [group, rows.map((r) => `${r.key} ${r.group}`)]));

  it('are who else could take a prompt, one waiting on your answer among them, apart from what else could be done with it', () => {
    expect(keys(suggestedApart(all, true))).toEqual({ likely: [], sends: ['send:wren suggested', 'open:kestrel suggested'], otherwise: ['open:wren otherwise', 'start:app otherwise', 'todo:app otherwise'] });
  });

  it('are first the sessions a search may mean, but for those it found', () => {
    expect(keys(suggestedApart(all, false))).toEqual({ likely: ['open:kestrel likely', 'open:wren likely'], sends: ['send:wren suggested'], otherwise: ['start:app otherwise', 'todo:app otherwise'] });
    expect(keys(suggestedApart(all, false, new Set([WREN]))).likely).toEqual(['open:kestrel likely']);
  });
});

describe('what ⏎ does until you pick a row', () => {
  const found = sessionRow({ group: 'found' });
  const sends = suggestRow(send);

  it('starts a prompt, whatever could take it and whatever its words found', () => {
    expect(leadingKey([sends, sendToRow, found], { prompt: true, searching: true })).toBe(COMPOSE);
    expect(leadingKey([], { prompt: true, searching: false })).toBe(COMPOSE);
  });

  it('opens the first thing a search found, never sending or starting what was typed to find it', () => {
    expect(leadingKey([found, prRow, sends], { prompt: false, searching: true })).toBe(KESTREL);
    expect(leadingKey([sends, sendToRow, moreRow, todoRow()], { prompt: false, searching: true })).toBe('todo:t1');
  });

  it('starts what a search found nothing for, whatever Jev thinks it means', () => {
    expect(leadingKey([{ ...suggestRow(open), group: 'likely' }, sends], { prompt: false, searching: true })).toBe(COMPOSE);
    expect(leadingKey([sends, suggestRow(start), sendToRow], { prompt: false, searching: true })).toBe(COMPOSE);
  });

  it('does the first row with nothing looked for, and starts with nothing listed', () => {
    expect(leadingKey([sessionRow(), reviewRow], { prompt: false, searching: false })).toBe(KESTREL);
    expect(leadingKey([skillRow], { prompt: false, searching: false })).toBe(skillRow.key);
    expect(leadingKey([], { prompt: false, searching: false })).toBe(COMPOSE);
  });
});

describe('what a row dragged out of the panel pins to the desktop', () => {

  it('is its session, todo or PR, a suggestion’s being the session it names', () => {
    const pinned = (r: Row | undefined) => [deskPin(r), deskTitle(r)];
    expect(pinned(sessionRow())).toEqual([{ ref: 'session', key: KESTREL }, 'Kestrel']);
    expect(pinned(suggestRow(send))).toEqual([{ ref: 'session', key: WREN }, 'Wren']);
    expect(pinned(suggestRow(open))).toEqual([{ ref: 'session', key: KESTREL }, 'Kestrel']);
    expect(pinned(todoRow())).toEqual([{ ref: 'todo', key: 't1' }, 'Ship the login']);
    expect(pinned(reviewRow)).toEqual([{ ref: 'pr', key: pr.key }, '#12 Kestrel login']);
    expect(pinned(prRow)).toEqual([{ ref: 'pr', key: pr.key }, '#12 Kestrel login']);
  });

  it('is a bot’s face for its session now, which follows it across its sessions', () => {
    const bots = { ...kestrel, bot: { id: 'b-sec', slug: 'security', name: 'Security', n: 3, current: true } };
    expect(deskPin(suggestRow({ ...open, session: bots }))).toEqual({ ref: 'bot', key: 'b-sec' });
    // An earlier session of the bot's is its own card.
    expect(deskPin(suggestRow({ ...open, session: { ...bots, bot: { ...bots.bot, current: false } } }))).toEqual({ ref: 'session', key: KESTREL });
  });

  it('is nothing for what has no card: a start, a todo to save, more results, Send to, a skill, no row at all', () => {
    for (const r of [suggestRow(start), suggestRow(save), moreRow, sendToRow, skillRow, undefined]) expect([deskPin(r), deskTitle(r)], r?.key).toEqual([null, '']);
  });

  it('is nothing for a session on another device or an archived one, though the pointer still holds its title', () => {
    const away = fx.lane({ ...app, device: fx.deviceView({ name: 'Mac mini' }) });
    expect([deskPin(sessionRow({ lane: away })), deskTitle(sessionRow({ lane: away }))]).toEqual([null, 'Kestrel']);
    const archived = { ...kestrel, archived: true };
    expect([deskPin(sessionRow({ session: archived })), deskTitle(sessionRow({ session: archived }))]).toEqual([null, 'Kestrel']);
  });

  it('calls a todo with no title Untitled', () => {
    expect(deskTitle(todoRow({ item: todoItem({ ...todo, title: '' }, new Map(), new Map(), new Map()) }))).toBe('Untitled');
  });
});

describe('rowSections', () => {
  const groups = (rows: Row[], how: Partial<Parameters<typeof rowSections>[1]> = {}) => rowSections(rows, { routed: false, searching: false, inSendTo: false, ...how }).map((s) => [s.group, s.rows.map((r) => r.key)]);
  const found = sessionRow({ group: 'found' });
  const foundToo = sessionRow({ key: WREN, session: wren, group: 'found' });

  it('puts each run of rows of one group under its heading, in the rows’ order', () => {
    expect(groups([sessionRow(), reviewRow, sessionRow({ key: WREN, session: wren, group: 'unread' }), todoRow({ group: 'ready' })])).toEqual([
      ['needs', [KESTREL]],
      ['reviews', [pr.key]],
      ['unread', [WREN]],
      ['ready', ['todo:t1']],
    ]);
    expect(groups([found, foundToo, moreRow, todoRow(), prRow])).toEqual([
      ['found', [KESTREL, WREN, 'more:found']],
      ['todos', ['todo:t1']],
      ['prs', [`pr:${pr.key}`]],
    ]);
    expect(groups([])).toEqual([]);
  });

  // Sessions showed twice, around another group, and the page kept copies of old rows under the second.
  it('lists a group under one heading, where its first row is, when its rows come apart', () => {
    expect(groups([found, todoRow(), foundToo, moreRow, prRow], { searching: true })).toEqual([
      ['found', [KESTREL, WREN, 'more:found']],
      ['todos', ['todo:t1']],
      ['prs', [`pr:${pr.key}`]],
    ]);
  });

  it('keeps who else could take a prompt there, first, while it goes to Jev, with nobody suggested yet', () => {
    expect(groups([found], { routed: true })).toEqual([
      ['suggested', []],
      ['found', [KESTREL]],
    ]);
    // Once someone is suggested it's the suggestions' own heading.
    expect(groups([sendToRow, found], { routed: true })).toEqual([
      ['suggested', ['sendto']],
      ['found', [KESTREL]],
    ]);
  });

  it('lists a project’s default bot with who else could take a prompt, under one heading', () => {
    const bot = { ...suggestRow(send), kind: 'bot', key: 'bot-handoff:b-coord', group: 'handoff' } as unknown as Row;
    expect(groups([bot, suggestRow(send), sendToRow])).toEqual([['suggested', ['bot-handoff:b-coord', 'send:wren', 'sendto']]]);
  });

  it('keeps the last answer’s groups where they were while the next is worked out', () => {
    expect(groups([sendToRow, found], { routed: true, stale: ['suggested', 'otherwise'] })).toEqual([
      ['suggested', ['sendto']],
      ['found', [KESTREL]],
      ['otherwise', []],
    ]);
    expect(groups([found, sendToRow], { searching: true, stale: ['likely', 'suggested'] })).toEqual([
      ['found', [KESTREL]],
      ['likely', []],
      ['suggested', ['sendto']],
    ]);
  });

  it('keeps Sessions there, first, while there’s a search that found none', () => {
    expect(groups([], { searching: true })).toEqual([['found', []]]);
    expect(groups([todoRow(), sendToRow], { searching: true })).toEqual([
      ['found', []],
      ['todos', ['todo:t1']],
      ['suggested', ['sendto']],
    ]);
  });

  it('in Send to, has Send to’s heading with no session found, and never Suggested', () => {
    expect(groups([], { inSendTo: true, routed: true })).toEqual([['sendto', []]]);
    expect(groups([sessionRow({ group: 'sendto' })], { inSendTo: true, routed: true })).toEqual([['sendto', [KESTREL]]]);
  });
});
