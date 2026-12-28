// @ts-expect-error no @types/node
import { readFileSync } from 'node:fs';
// @ts-expect-error no @types/node
import { fileURLToPath } from 'node:url';
import { beforeEach, describe, expect, it, vi } from 'vitest';

const api = vi.hoisted(() => ({
  sendToSession: vi.fn(),
  resumeSession: vi.fn(),
  markSeen: vi.fn(),
  archiveSession: vi.fn(),
  renameSession: vi.fn(),
  botSettings: vi.fn(),
  mergePr: vi.fn(),
  sessionAnswer: vi.fn(),
  sessionSteer: vi.fn(),
  sessionUnqueue: vi.fn(),
  reviewPr: vi.fn(),
  snoozeSessions: vi.fn(() => Promise.resolve(null)),
  snoozeReviews: vi.fn(() => Promise.resolve(null)),
  // What a window tells the others it put ahead or took back.
  emitAhead: vi.fn(),
}));
vi.mock('./api', () => ({
  ...api,
  onAhead: () => () => {},
  windowLabel: () => 'test',
}));

import { answerAhead, barAhead, boardAhead, boardView, BY_CODEALONG, CODEALONG_GIVEN_ENDS, CODEALONG_GIVEN_OPENS, CODEALONG_HEADER_ENDS, CODEALONG_HEADER_OPENS, CODEALONG_OUT_LOUD, CONFIRM_MS, fromCodealong, withLabels, heldWords, lanesAhead, logoOf, mergeAhead, mergeDoneAhead, recorded, renameAhead, reviewAhead, sendAhead, sentWorthSaying, settled, snoozeAhead, snoozedFrom, snoozeReviewsAhead, startsNewTurn, steerAhead, unqueueAhead, type Ahead, type View } from './ahead';
import { readDraft, writeDraft } from './drafts';
import { bayOf, stuckMidTurn } from './lanes';
import * as fx from './testing/fixtures';
import type { BarFeed, BarItem, BarRecent, BarSnoozed, Label, Lane, Session, Verdict } from './types';

const NOW = 1_790_200_000_000;

const session = (key: string, status: Session['status'], extra: Partial<Session> = {}): Session =>
  fx.session({
    key,
    status,
    live: true,
    title: `Task ${key}`,
    lastActivity: NOW - 60_000,
    lastPromptAt: NOW - 120_000,
    statusSince: NOW - 60_000,
    excerpt: 'Did it',
    headline: 'from the engine',
    detail: 'from the engine',
    ...extra,
  });

const lane = (sessions: Session[]): Lane => {
  const [bay, glyph] = bayOf(sessions, null);
  return fx.lane({ id: '/r', sessions, bay, glyph, headline: 'lane from the engine' });
};

const change = (c: Ahead['change'], extra: Partial<Ahead> = {}): Ahead => ({ id: `id-${Math.random()}`, change: c, at: NOW, doneAt: null, shownAt: null, ...extra });
const send = (key: string, extra: Partial<Ahead> = {}, working = false): Ahead => change({ kind: 'send', key, text: 'Also the docs', working, starts: true }, extra);

describe('lanesAhead', () => {
  it('shows a finished turn marked seen as idle, and the lane with it', () => {
    const lanes = [lane([session('a', 'unread')])];
    const [l] = lanesAhead(lanes, [change({ kind: 'seen', keys: ['a'] })]);
    expect(l.sessions[0].status).toBe('idle');
    expect([l.sessions[0].headline, l.sessions[0].detail]).toEqual(['`claude` · Task a', l.sessions[0].excerpt]);
    expect([l.bay, l.glyph, l.headline]).toEqual(['idle', 'idle', '`claude` · Task a']);
  });

  it('shows a session marked unread as your turn at once, from when it was marked', () => {
    const [l] = lanesAhead([lane([session('a', 'idle'), session('b', 'working')])], [change({ kind: 'unread', keys: ['a', 'b'] })]);
    // One that's working shows that.
    expect(l.sessions.map((s) => s.status)).toEqual(['unread', 'working']);
    expect(l.sessions[0].statusSince).toBe(NOW);
  });

  it('brings back a turn its agent marked seen as yours, no longer saying its agent saw it', () => {
    const seen = { at: NOW - 90_000, note: 'Nothing new on the deploy' };
    const [l] = lanesAhead([lane([session('a', 'idle', { agentSeen: seen }), session('b', 'idle', { agentSeen: seen })])], [change({ kind: 'unread', keys: ['a'] })]);
    expect(l.sessions.map((s) => [s.status, s.agentSeen])).toEqual([
      ['unread', undefined],
      ['idle', seen],
    ]);
  });

  it('settles a reply that asks you something, but not a permission prompt', () => {
    const asks = session('a', 'needs', { asks: true });
    const prompt = session('b', 'needs');
    const [l] = lanesAhead([lane([asks, prompt])], [change({ kind: 'seen', keys: ['a', 'b'] })]);
    expect(l.sessions.map((s) => s.status)).toEqual(['idle', 'needs']);
    expect(l.bay).toBe('needs');
  });

  it('settles a turn that was cut off, but not another error', () => {
    const cut = session('a', 'error', { cutOff: NOW - 60_000 });
    const error = session('b', 'error');
    const [l] = lanesAhead([lane([cut, error])], [change({ kind: 'seen', keys: ['a', 'b'] })]);
    expect(l.sessions.map((s) => s.status)).toEqual(['idle', 'error']);
  });

  it('takes an archived session out of its lane’s status', () => {
    const [l] = lanesAhead([lane([session('a', 'unread'), session('b', 'idle')])], [change({ kind: 'archive', key: 'a', archived: true })]);
    expect(l.sessions[0].archived).toBe(true);
    expect(l.bay).toBe('idle');
  });

  it('shows a session sent a message as working until the board shows it took it', () => {
    const lanes = [lane([session('a', 'idle')])];
    const going = send('a');
    const [l] = lanesAhead(lanes, [going]);
    expect([l.sessions[0].status, l.sessions[0].statusSince, l.sessions[0].lastPromptAt]).toEqual(['working', NOW, NOW]);
    expect([l.bay, l.headline, l.detail]).toEqual(['working', '`claude` · Task a', `{for:${NOW}} · Did it`]);
    // Once the board shows it working, or at a status it came to since, or it lapsed, the board
    // has the say.
    expect(lanesAhead([lane([session('a', 'working', { statusSince: NOW + 300 })])], [going])[0].sessions[0].statusSince).toBe(NOW + 300);
    const asked = [lane([session('a', 'needs', { statusSince: NOW + 900 })])];
    expect(lanesAhead(asked, [going])).toBe(asked);
    expect(lanesAhead(lanes, [{ ...going, lapsed: true }])).toBe(lanes);
  });

  it('keeps a session sent a message working while its record has the prompt and its board doesn’t yet', () => {
    // A reply that asked you something, and the message to it taken in: the conversation, or the
    // board's time of the prompt, can show that before the board shows the turn it started.
    const lanes = [lane([session('a', 'needs', { asks: true, statusSince: NOW - 60_000, lastPromptAt: NOW + 200 })])];
    const [l] = lanesAhead(lanes, [send('a', { doneAt: NOW + 100, takenAt: NOW + 300 })]);
    expect([l.sessions[0].status, l.sessions[0].asks, l.bay]).toEqual(['working', false, 'working']);
  });

  it('shows a session whose call was answered as working, until it waits on another', () => {
    const lanes = [lane([session('a', 'needs', { excerpt: 'Bash: npm test', stalledSince: NOW - 5_000, need: 'stuck' })])];
    const answer = change({ kind: 'answer', key: 'a', since: NOW - 60_000 });
    const [l] = lanesAhead(lanes, [answer]);
    expect([l.sessions[0].status, l.sessions[0].statusSince, l.sessions[0].stalledSince]).toEqual(['working', NOW, null]);
    // What it waited on goes with the status that said so.
    expect(l.sessions[0].need).toBeUndefined();
    expect([l.bay, l.headline, l.detail]).toEqual(['working', '`claude` · Task a', `{for:${NOW}} · Bash: npm test`]);
    // A call asked after the one answered is another, and a reply that asks something isn't a call.
    expect(lanesAhead([lane([session('a', 'needs', { statusSince: NOW + 2_000 })])], [answer])[0].sessions[0].status).toBe('needs');
    expect(lanesAhead([lane([session('a', 'needs', { asks: true })])], [answer])[0].sessions[0].status).toBe('needs');
  });

  it('takes an archived session sent a message out of the archive while it’s on its way', () => {
    const lanes = [lane([session('a', 'idle', { archived: true }), session('b', 'working', { archived: true }), session('c', 'stopped', { archived: true })])];
    const opens = change({ kind: 'send', key: 'c', text: 'x', working: false, starts: false });
    const [l] = lanesAhead(lanes, [send('a'), send('b', {}, true), opens]);
    expect(l.sessions.map((s) => [s.archived, s.status])).toEqual([
      [false, 'working'],
      [false, 'working'],
      [false, 'stopped'],
    ]);
    // An archive after it wins, and once it went, the board has the say: an archive that came
    // after it and settled isn't undone while the message waits to be taken in.
    expect(lanesAhead(lanes, [send('b', {}, true), change({ kind: 'archive', key: 'b', archived: true })])[0].sessions[1].archived).toBe(true);
    expect(lanesAhead(lanes, [send('b', { doneAt: NOW + 100 }, true)])).toBe(lanes);
  });

  it('leaves a working session as it is, and a message that opens an app instead', () => {
    const lanes = [lane([session('a', 'working'), session('b', 'idle')])];
    expect(lanesAhead(lanes, [send('a', {}, true), change({ kind: 'send', key: 'b', text: 'x', working: false, starts: false })])).toBe(lanes);
  });

  it('does not move a session waiting on an approval to working when a follow-up is queued behind its open turn', () => {
    const approval = session('a', 'needs', { hosted: true, need: 'approval', excerpt: 'MCP server requests to open a URL' });
    const lanes = [lane([approval])];
    // Even if the send started with working: false (e.g. an approval arrived just before the send),
    // once the engine queues it (`queuedAs`) or the board lists it held (`queued`), it must not mask `needs`.
    expect(lanesAhead(lanes, [send('a', { doneAt: NOW + 100, queuedAs: 'acp-q-1' })])).toBe(lanes);
    expect(lanesAhead(lanes, [send('a', { doneAt: NOW + 100, queued: true })])).toBe(lanes);
    expect(lanesAhead(lanes, [send('a', {}, true)])).toBe(lanes);
  });

  it('snoozes a session without moving its lane, and wakes one as Your turn', () => {
    const lanes = [lane([session('a', 'needs'), session('b', 'idle', { snoozedUntil: NOW + 60_000 })])];
    const [l] = lanesAhead(lanes, [change({ kind: 'snooze', keys: ['a'], until: NOW + 900_000 })]);
    expect([l.sessions[0].snoozedUntil, l.bay, l.headline]).toEqual([NOW + 900_000, 'needs', 'lane from the engine']);
    const [woke] = lanesAhead(lanes, [change({ kind: 'snooze', keys: ['b'], until: null })]);
    expect([woke.sessions[1].snoozedUntil, woke.sessions[1].status]).toEqual([undefined, 'unread']);
  });

  it('updates both headlines immediately when snoozing or waking a working bot with questions', () => {
    const bot = { id: 'b-watch', slug: 'watch', name: 'Watch', n: 1, current: true, askedAt: NOW - 10_000 };
    const asking = '`claude` asks you · Task a';
    const working = '`claude` · Task a';
    const start = lane([session('a', 'working', { bot, headline: asking })]);
    const [later] = lanesAhead([start], [change({ kind: 'snooze', keys: ['a'], until: NOW + 60_000 })]);
    expect([later.bay, later.headline, later.sessions[0].headline]).toEqual(['working', working, working]);
    const [back] = lanesAhead([later], [change({ kind: 'snooze', keys: ['a'], until: null })]);
    expect([back.bay, back.headline, back.sessions[0].headline]).toEqual(['needs', asking, asking]);
  });

  it('sets aside a session that needs you, and nothing else', () => {
    const lanes = [lane([session('q', 'needs', { need: 'question' }), session('u', 'unread'), session('w', 'working')])];
    const [l] = lanesAhead(lanes, [change({ kind: 'aside', keys: ['q', 'u', 'w'] })]);
    expect(l.sessions.map((s) => [s.key, s.status, s.aside])).toEqual([
      ['q', 'needs', NOW],
      ['u', 'unread', undefined],
      ['w', 'working', undefined],
    ]);
    // It goes once the board shows it set aside, or no longer needing you.
    const asked = change({ kind: 'aside', keys: ['q'] }, { doneAt: NOW, shownAt: null });
    const view = (s: Session): View => ({ boardAt: NOW, find: () => ({ title: s.title, status: s.status, statusSince: null, lastPromptAt: null, archived: false, asks: false, snoozedUntil: null, aside: s.aside != null, quiet: false, queuedAt: null }) });
    expect(settled(asked, view(session('q', 'needs')), NOW)).toBe(asked);
    expect(settled(asked, view(session('q', 'needs', { aside: NOW })), NOW)).toBeNull();
    expect(settled(asked, view(session('q', 'working')), NOW)).toBeNull();
  });

  it('lets a seen go once a side conversation answered after it, though no board showed it seen', () => {
    const seen = change({ kind: 'seen', keys: ['u'] }, { doneAt: NOW, shownAt: null });
    const view = (answeredAt?: number): View => ({ boardAt: NOW + 1_000, find: () => ({ title: 'u', status: 'unread', statusSince: NOW + 500, lastPromptAt: null, archived: false, asks: false, snoozedUntil: null, quiet: false, queuedAt: null, answeredAt }) });
    expect(settled(seen, view(), NOW + 1_000)).toBe(seen);
    expect(settled(seen, view(NOW - 60_000), NOW + 1_000)).toBe(seen);
    expect(settled(seen, view(NOW + 500), NOW + 1_000)).toBeNull();
  });

  it('quiets a finished turn out of Your turn at once, and leaves what needs you', () => {
    const lanes = [lane([session('u', 'unread'), session('n', 'needs', { asks: true }), session('i', 'idle')])];
    const [l] = lanesAhead(lanes, [change({ kind: 'quiet', keys: ['u', 'n'], quiet: true })]);
    expect(l.sessions.map((s) => [s.key, s.status, !!s.quiet])).toEqual([
      ['u', 'idle', true],
      ['n', 'needs', true],
      ['i', 'idle', false],
    ]);
    expect(l.bay).toBe('needs');
    // Made heard again, it waits for the board to say whether there's a turn you haven't seen.
    const [heard] = lanesAhead([lane([session('u', 'idle', { quiet: true })])], [change({ kind: 'quiet', keys: ['u'], quiet: false })]);
    expect([heard.sessions[0].status, heard.sessions[0].quiet]).toEqual(['idle', false]);
    const quiet = [lane([session('q', 'idle', { quiet: true })])];
    expect(lanesAhead(quiet, [change({ kind: 'quiet', keys: ['q'], quiet: true })])).toBe(quiet);
  });

  it('labels sessions at once, by name, a label already on one not put on twice', () => {
    const bug: Label = { id: 'l1', name: 'Bug', color: 'red' };
    const release: Label = { id: 'l2', name: 'Release', color: 'blue' };
    const lanes = [lane([session('a', 'idle', { labels: [bug] }), session('b', 'idle')])];
    const [l] = lanesAhead(lanes, [change({ kind: 'label', keys: ['a', 'b'], add: [{ ...bug, id: 'other' }, release], remove: [] })]);
    expect(l.sessions.map((s) => (s.labels ?? []).map((x) => x.id))).toEqual([
      ['l1', 'l2'],
      ['other', 'l2'],
    ]);
    const [off] = lanesAhead(lanes, [change({ kind: 'label', keys: ['a'], add: [], remove: ['BUG'] })]);
    expect(off.sessions[0].labels).toEqual([]);
    expect(lanesAhead(lanes, [change({ kind: 'label', keys: ['a'], add: [bug], remove: [] })])).toBe(lanes);
    expect(withLabels([bug, release], [bug], ['release'])).toEqual([bug]);
  });

  it('moves a session to the top at once, bringing back one whose turn you saw, until it’s seen', () => {
    const lanes = [lane([session('u', 'unread'), session('i', 'idle'), session('z', 'needs', { snoozedUntil: NOW + 60_000 })])];
    const [l] = lanesAhead(lanes, [change({ kind: 'raise', keys: ['u', 'i', 'z'], raised: true })]);
    expect(l.sessions.map((s) => [s.key, s.status, !!s.raised, s.snoozedUntil ?? null])).toEqual([
      ['u', 'unread', true, null],
      ['i', 'unread', true, null],
      ['z', 'needs', true, null],
    ]);
    // Seen, or snoozed, it's no longer first.
    const top = [lane([session('u', 'unread', { raised: { at: NOW } })])];
    expect(lanesAhead(top, [change({ kind: 'seen', keys: ['u'] })])[0].sessions[0].raised).toBeUndefined();
    expect(lanesAhead(top, [change({ kind: 'snooze', keys: ['u'], until: NOW + 60_000 })])[0].sessions[0].raised).toBeUndefined();
    expect(lanesAhead(top, [change({ kind: 'raise', keys: ['u'], raised: false })])[0].sessions[0].raised).toBeUndefined();
  });

  it('marks a session’s work urgent and clears it at once, bringing back nothing you’ve seen', () => {
    const lanes = [lane([session('u', 'unread'), session('i', 'idle'), session('z', 'needs', { snoozedUntil: NOW + 60_000 })])];
    const [l] = lanesAhead(lanes, [change({ kind: 'urgent', keys: ['u', 'i', 'z'], urgent: true })]);
    expect(l.sessions.map((s) => [s.key, s.status, !!s.urgent, s.raised?.kind, s.snoozedUntil ?? null])).toEqual([
      ['u', 'unread', true, 'urgent', null],
      ['i', 'idle', true, 'urgent', null],
      ['z', 'needs', true, 'urgent', NOW + 60_000],
    ]);
    const urgent = { at: NOW - 9_000, kind: 'urgent' as const, agent: true };
    const marked = [lane([session('u', 'unread', { raised: { at: NOW }, urgent })])];
    // Seen, snoozed, answered or put back in line, its work is still urgent.
    for (const c of [{ kind: 'seen', keys: ['u'] }, { kind: 'snooze', keys: ['u'], until: NOW + 60_000 }, { kind: 'raise', keys: ['u'], raised: false }] as const)
      expect(lanesAhead(marked, [change({ ...c, keys: [...c.keys] })])[0].sessions[0]).toMatchObject({ urgent, raised: urgent });
    expect(lanesAhead(marked, [send('u')])[0].sessions[0]).toMatchObject({ status: 'working', urgent, raised: urgent });
    const [cleared] = lanesAhead(marked, [change({ kind: 'raise', keys: ['u'], raised: false }), change({ kind: 'urgent', keys: ['u'], urgent: false })])[0].sessions;
    expect([cleared.urgent, cleared.raised]).toEqual([undefined, undefined]);
  });

  it('makes a session Loud at once, and quieting it takes that off', () => {
    const lanes = [lane([session('u', 'unread'), session('q', 'idle', { quiet: true }), session('z', 'needs', { snoozedUntil: NOW + 60_000 })])];
    const [l] = lanesAhead(lanes, [change({ kind: 'loud', keys: ['u', 'q', 'z'], loud: true })]);
    // Quiet no more; whether the turn it ended waits on you is the board's to say.
    expect(l.sessions.map((s) => [s.key, s.status, s.raised?.kind, !!s.quiet, s.snoozedUntil ?? null])).toEqual([
      ['u', 'unread', 'loud', false, null],
      ['q', 'idle', 'loud', false, null],
      ['z', 'needs', 'loud', false, NOW + 60_000],
    ]);
    const loud = { at: NOW - 9_000, kind: 'loud' as const };
    const marked = [lane([session('u', 'unread', { raised: loud, loud })])];
    expect(lanesAhead(marked, [change({ kind: 'seen', keys: ['u'] })])[0].sessions[0]).toMatchObject({ status: 'idle', loud, raised: loud });
    const [quiet] = lanesAhead(marked, [change({ kind: 'quiet', keys: ['u'], quiet: true })])[0].sessions;
    expect([quiet.status, quiet.quiet, quiet.loud, quiet.raised]).toEqual(['idle', true, undefined, undefined]);
    const made = change({ kind: 'loud', keys: ['u'], loud: true }, { doneAt: NOW });
    expect(settled(made, boardView(NOW, [lanes]), NOW)).not.toBeNull();
    expect(settled(made, boardView(NOW, [marked]), NOW)).toBeNull();
  });

  it('quiets a bot by its session, whether or not its last turn said anything', () => {
    const night = { id: 'b-1', name: 'Night', slug: 'night', n: 1, current: true };
    const lanes = [lane([session('b', 'idle', { quiet: true, bot: night })])];
    const quiet = change({ kind: 'quiet', keys: ['b'], quiet: true }, { doneAt: NOW });
    expect(lanesAhead(lanes, [quiet])[0].sessions[0].bot?.heard).toBe('quiet');
    expect(settled(quiet, boardView(NOW, [lanes]), NOW)).not.toBeNull();
    const quieted = [lane([session('b', 'idle', { quiet: true, bot: { ...night, heard: 'quiet' } })])];
    expect(settled(quiet, boardView(NOW, [quieted]), NOW)).toBeNull();
    // Made Loud, it's Quiet no more, and neither once that's taken off.
    const loud = lanesAhead(quieted, [change({ kind: 'loud', keys: ['b'], loud: true })]);
    expect([loud[0].sessions[0].bot?.heard, !!loud[0].sessions[0].loud]).toEqual(['loud', true]);
    expect(lanesAhead(loud, [change({ kind: 'loud', keys: ['b'], loud: false })])[0].sessions[0].bot?.heard).toBeUndefined();
  });

  it('takes a page sent mid-turn up as you see it or answer it, its turn going on', () => {
    const page = { at: NOW - 9_000, kind: 'paged' as const, agent: true, note: 'Search is down' };
    const lanes = [lane([session('p', 'working', { paged: page, raised: page }), session('w', 'working')])];
    expect([lanes[0].bay, logoOf(lanes, [])]).toEqual(['needs', 'needs']);
    for (const c of [change({ kind: 'seen', keys: ['p'] }), send('p', {}, true)]) {
      const [l] = lanesAhead(lanes, [c]);
      expect([l.sessions[0].status, l.sessions[0].paged, l.sessions[0].raised]).toEqual(['working', undefined, undefined]);
      expect([l.bay, logoOf([l], [])]).toEqual(['working', 'working']);
    }
    expect(settled(change({ kind: 'seen', keys: ['p'] }, { doneAt: NOW }), boardView(NOW, [lanes]), NOW)).not.toBeNull();
  });

  it('leaves a page that came while your message waits in the queue', () => {
    const page = { at: NOW + 500, kind: 'paged' as const, agent: true };
    const lanes = [lane([session('p', 'working', { paged: page, raised: page })])];
    const [l] = lanesAhead(lanes, [send('p', { doneAt: NOW + 100, queued: true }, true)]);
    expect([l.sessions[0].paged, l.sessions[0].raised, l.bay]).toEqual([page, page, 'needs']);
  });

  it('takes a page up as you answer the call it waits on, and leaves your move and urgent work', () => {
    const page = { at: NOW - 9_000, kind: 'paged' as const, agent: true };
    const urgent = { at: NOW - 9_000, kind: 'urgent' as const, agent: true };
    const moved = { at: NOW - 9_000 };
    const answered = (extra: Partial<Session>) => {
      const [l] = lanesAhead([lane([session('p', 'needs', { paged: page, ...extra })])], [change({ kind: 'answer', key: 'p', since: NOW })]);
      return [l.sessions[0].status, l.sessions[0].paged, l.sessions[0].raised, l.bay];
    };
    expect(answered({ raised: page })).toEqual(['working', undefined, undefined, 'working']);
    expect(answered({ raised: page, urgent })).toEqual(['working', undefined, urgent, 'working']);
    expect(answered({ raised: moved })).toEqual(['working', undefined, moved, 'working']);
  });

  it('names a renamed session, in its headline and its lane’s', () => {
    const lanes = [lane([session('a', 'working'), session('b', 'idle')])];
    const [l] = lanesAhead(lanes, [change({ kind: 'rename', key: 'a', title: 'Fix the login redirect' })]);
    expect([l.sessions[0].title, l.sessions[0].headline, l.headline]).toEqual(['Fix the login redirect', '`claude` · Fix the login redirect', '`claude` · Fix the login redirect']);
    expect(l.sessions[1]).toBe(lanes[0].sessions[1]);
    // Once the board has the name, nothing changes.
    expect(lanesAhead(lanes, [change({ kind: 'rename', key: 'b', title: 'Task b' })])).toBe(lanes);
  });

  it('hands back the same lanes when nothing applies', () => {
    const lanes = [lane([session('a', 'idle')])];
    expect(lanesAhead(lanes, [])).toBe(lanes);
    expect(lanesAhead(lanes, [change({ kind: 'seen', keys: ['a'] })])).toBe(lanes);
  });

  it('colors the mark from what’s left', () => {
    const lanes = lanesAhead([lane([session('a', 'unread'), session('b', 'working')])], [change({ kind: 'seen', keys: ['a'] })]);
    expect(logoOf(lanes, [])).toBe('working');
  });
});

describe('boardAhead', () => {
  it('snoozes a review asked of you, and the mark leaves it out', () => {
    const asked = fx.prItem({ number: 1, reviewRequested: true });
    const other = fx.prItem({ number: 2 });
    const board = fx.board({ lanes: [lane([session('a', 'idle')])], prs: [asked, other], logoStatus: 'needs' });
    const out = boardAhead(board, [change({ kind: 'review-snooze', keys: [asked.key, other.key], until: NOW + 900_000 })]);
    expect(out.prs.map((p) => p.snoozedUntil ?? null)).toEqual([NOW + 900_000, null]);
    expect(out.prs[1]).toBe(other);
    expect(out.lanes).toBe(board.lanes);
    expect(out.logoStatus).toBe('idle');
    // Woken, it waits on you again.
    const back = boardAhead(out, [change({ kind: 'review-snooze', keys: [asked.key], until: null })]);
    expect(back.prs[0].snoozedUntil).toBeNull();
    expect(back.logoStatus).toBe('needs');
    expect(boardAhead(board, [change({ kind: 'review-snooze', keys: [other.key], until: NOW + 1 })])).toBe(board);
  });

  it('snoozes a merge of yours that waits on you as it does a review, and the mark counts it till then', () => {
    const ready = fx.prItem({ number: 3, mine: true, state: 'approved', merge: 'clean', waitsToMerge: true });
    const board = fx.board({ lanes: [lane([session('a', 'idle')])], prs: [ready], logoStatus: 'needs' });
    expect(logoOf(board.lanes, board.prs)).toBe('needs');
    const out = boardAhead(board, [change({ kind: 'review-snooze', keys: [ready.key], until: NOW + 900_000 })]);
    expect(out.prs[0].snoozedUntil).toBe(NOW + 900_000);
    expect(out.logoStatus).toBe('idle');
  });

  it('leaves reviews and merges out of the mark independently while the queue does', () => {
    const asked = fx.prItem({ number: 1, reviewRequested: true });
    const also = fx.prItem({ number: 2, reviewRequested: true });
    const ready = fx.prItem({ number: 3, mine: true, state: 'approved', merge: 'clean', waitsToMerge: true });
    const idle = [lane([session('a', 'idle')])];
    expect(logoOf(idle, [asked], ['needs', 'merges', 'unread'])).toBe('idle');
    expect(logoOf(idle, [ready], ['needs', 'merges', 'unread'])).toBe('needs');
    expect(logoOf(idle, [ready], ['needs', 'reviews', 'unread'])).toBe('idle');
    expect(logoOf(idle, [asked], ['needs', 'reviews', 'unread'])).toBe('needs');
    const board = fx.board({ lanes: idle, prs: [asked, also], logoStatus: 'idle', queue: { order: ['needs', 'due', 'unread', 'ready'], due_within: 0, newest_first: false } });
    // Snoozing one leaves the other asked of you, which the mark doesn't count.
    const out = boardAhead(board, [change({ kind: 'review-snooze', keys: [asked.key], until: NOW + 900_000 })]);
    expect(out.logoStatus).toBe('idle');
    // With only merges in the queue, snoozing the merge drops the mark even while a review waits.
    const mergesOnly = fx.board({ lanes: idle, prs: [asked, ready], logoStatus: 'needs', queue: { order: ['needs', 'merges', 'unread'], due_within: 0, newest_first: false } });
    expect(boardAhead(mergesOnly, [change({ kind: 'review-snooze', keys: [ready.key], until: NOW + 900_000 })]).logoStatus).toBe('idle');
  });

  it('takes a todo done, snoozed or started out of the todos that wait on you', () => {
    const todo = (id: string) => ({ id, title: id, project: 'P', callsign: null, due: null, since: NOW, order: 0 });
    const board = fx.board({ lanes: [lane([session('a', 'idle')])], todoQueue: { due: [todo('due'), todo('both')], ready: [todo('ready')] } });
    const out = boardAhead(board, [change({ kind: 'todo-left', ids: ['due', 'ready'] })]);
    expect(out.todoQueue).toEqual({ due: [todo('both')], ready: [] });
    expect(out.lanes).toBe(board.lanes);
    // One the lists don't have changes nothing.
    expect(boardAhead(board, [change({ kind: 'todo-left', ids: ['gone'] })])).toBe(board);
  });

  it('shows a PR merged as it’s asked, out of what waits on your review', () => {
    const asked = fx.prItem({ number: 1, reviewRequested: true, state: 'approved', mergedAt: null, closedAt: null });
    const other = fx.prItem({ number: 2 });
    const board = fx.board({ lanes: [lane([session('a', 'idle')])], prs: [asked, other], logoStatus: 'needs' });
    const out = boardAhead(board, [change({ kind: 'pr-merge', key: asked.key })]);
    expect(out.prs[0]).toMatchObject({ state: 'merged', mergedAt: NOW, closedAt: NOW, reviewRequested: false });
    expect(out.prs[1]).toBe(other);
    expect(out.logoStatus).toBe('idle');
    // One the board shows merged already, or closed, is left as the board has it.
    const merged = { ...board, prs: [{ ...asked, state: 'merged' as const, mergedAt: NOW - 5 }] };
    expect(boardAhead(merged, [change({ kind: 'pr-merge', key: asked.key })])).toBe(merged);
  });

  it('takes a teammate’s agent’s question away with a review, but not one asked after it, and snoozes a PR for one', () => {
    const q = (id: string, at: number) => ({ id, project: 'Northwind', from: 'Sam', text: 'Ship it?', at });
    const pr = fx.prItem({ key: 'northwind/shop#12', reviewRequested: false, teamAsks: [q('before', NOW - 60_000), q('after', NOW + 60_000)] });
    const board = fx.board({ prs: [pr] });
    const [left] = boardAhead(board, [change({ kind: 'pr-review', key: pr.key, verdict: 'comment', commit: null })]).prs;
    expect(left.teamAsks?.map((a) => a.id)).toEqual(['after']);
    const [snoozed] = boardAhead(board, [change({ kind: 'review-snooze', keys: [pr.key], until: NOW + 900_000 })]).prs;
    expect(snoozed.snoozedUntil).toBe(NOW + 900_000);
  });

  it('takes a PR you reviewed out of what waits on your review as it’s asked', () => {
    const asked = fx.prItem({ number: 1, reviewRequested: true, snoozedUntil: null });
    const other = fx.prItem({ number: 2 });
    const board = fx.board({ lanes: [lane([session('a', 'idle')])], prs: [asked, other], logoStatus: 'needs' });
    const out = boardAhead(board, [change({ kind: 'pr-review', key: asked.key, verdict: 'approve', commit: null })]);
    expect(out.prs[0]).toMatchObject({ reviewRequested: false, state: asked.state });
    expect(out.prs[1]).toBe(other);
    expect(out.logoStatus).toBe('idle');
  });

  it('shows the review you gave a PR at once, until the board has it', () => {
    const pr = fx.prItem({ number: 1, headOid: 'c0ffee1aaaa', lastReview: { state: 'approved', commit: '0ld0ld0', at: NOW - 86_400_000 } });
    const board = fx.board({ prs: [pr] });
    const gave = (verdict: Verdict, commit: string | null) => boardAhead(board, [change({ kind: 'pr-review', key: pr.key, verdict, commit })]).prs[0].lastReview;
    // Of the commit it's at, unless it was a draft's, begun on another.
    expect(gave('approve', null)).toEqual({ state: 'approved', commit: 'c0ffee1aaaa', at: NOW });
    expect(gave('request-changes', 'bead123')).toEqual({ state: 'changes', commit: 'bead123', at: NOW });
    expect(gave('comment', null)?.state).toBe('commented');
    // The board's own, once it has yours or a later one, is what shows; a PR of yours has none.
    const shown = { ...board, prs: [{ ...pr, lastReview: { state: 'approved' as const, commit: 'c0ffee1aaaa', at: NOW + 400 } }] };
    expect(boardAhead(shown, [change({ kind: 'pr-review', key: pr.key, verdict: 'approve', commit: null })])).toBe(shown);
    const mine = { ...board, prs: [{ ...pr, mine: true, lastReview: undefined }] };
    expect(boardAhead(mine, [change({ kind: 'pr-review', key: pr.key, verdict: 'comment', commit: null })])).toBe(mine);
  });
});

describe('settled', () => {
  const view = (boardAt: number | null, s?: Partial<Session> & { status: Session['status'] }): View => ({
    boardAt,
    find: () => (s ? { title: s.title ?? 'Title', status: s.status, statusSince: s.statusSince ?? null, lastPromptAt: s.lastPromptAt ?? null, archived: s.archived ?? false, asks: false, snoozedUntil: s.snoozedUntil ?? null, quiet: s.quiet ?? false, queuedAt: s.queuedAt ?? null, queued: s.queued?.map((m) => m.id), returnedQueued: s.returnedQueued?.map((m) => m.id), stuck: stuckMidTurn({ stalledSince: s.stalledSince ?? null, background: s.background }) } : undefined),
  });

  it('keeps a seen until a board at least as new as the engine’s arrives', () => {
    const a = change({ kind: 'seen', keys: ['a'] }, { doneAt: NOW + 100, shownAt: NOW + 50 });
    // A board that came first still shows it unread, and the change holds.
    expect(settled(a, view(NOW + 40, { status: 'unread' }), NOW + 200)).toBe(a);
    // Even a board that looks right doesn't settle it: it may have turned unread again since.
    expect(settled(a, view(NOW + 50, { status: 'unread' }), NOW + 200)).toBeNull();
  });

  it('keeps a rename until the engine’s board arrives, or one from another device shows the name', () => {
    const a = change({ kind: 'rename', key: 'a', title: 'New name' }, { doneAt: NOW + 100, shownAt: NOW + 50 });
    expect(settled(a, view(NOW + 40, { status: 'idle', title: 'Old name' }), NOW + 200)).toBe(a);
    expect(settled(a, view(NOW + 50, { status: 'idle', title: 'New name' }), NOW + 200)).toBeNull();
    const remote = change({ kind: 'rename', key: 'a', title: 'New name' }, { doneAt: NOW + 100 });
    expect(settled(remote, view(NOW + 500, { status: 'idle', title: 'Old name' }), NOW + 1_000)).toBe(remote);
    expect(settled(remote, view(NOW + 900, { status: 'idle', title: 'New name' }), NOW + 1_000)).toBeNull();
  });

  it('waits on the engine, but not forever', () => {
    const a = change({ kind: 'seen', keys: ['a'] });
    expect(settled(a, view(NOW + 5_000, { status: 'idle' }), NOW + 5_000)).toBe(a);
    expect(settled(a, view(null), NOW + 61_000)).toBeNull();
  });

  it('keeps a review a while after the engine answered, its board showing it by then', () => {
    const a = change({ kind: 'pr-review', key: 'o/r#1', verdict: 'approve', commit: null });
    expect(settled(a, view(NOW + 90_000), NOW + 9_000)).toBe(a);
    const done = { ...a, doneAt: NOW + 3_000 };
    expect(settled(done, view(NOW + 9_000), NOW + 9_000)).toBe(done);
    expect(settled(done, view(NOW + 9_000), NOW + 24_000)).toBeNull();
  });

  it('keeps a merge until the engine’s board shows it, or a while with none', () => {
    const a = change({ kind: 'pr-merge', key: 'o/r#1' });
    expect(settled(a, view(NOW + 5_000), NOW + 5_000)).toBe(a);
    const done = { ...a, doneAt: NOW + 3_000, shownAt: NOW + 2_900 };
    expect(settled(done, view(NOW + 2_000), NOW + 3_100)).toBe(done);
    expect(settled(done, view(NOW + 2_900), NOW + 3_100)).toBeNull();
    expect(settled({ ...a, doneAt: NOW + 3_000 }, view(NOW + 9_000), NOW + 24_000)).toBeNull();
  });

  it('settles one the engine gave no board for (another device’s) once the view shows it', () => {
    const a = change({ kind: 'archive', key: 'a', archived: true }, { doneAt: NOW + 100 });
    expect(settled(a, view(NOW, { status: 'idle' }), NOW + 200)).toBe(a);
    expect(settled(a, view(NOW, { status: 'idle', archived: true }), NOW + 200)).toBeNull();
    expect(settled(a, view(NOW, { status: 'idle' }), NOW + 21_000)).toBeNull();
    const q = change({ kind: 'quiet', keys: ['a'], quiet: true }, { doneAt: NOW + 100 });
    expect(settled(q, view(NOW, { status: 'unread' }), NOW + 200)).toBe(q);
    expect(settled(q, view(NOW, { status: 'idle', quiet: true }), NOW + 200)).toBeNull();
    const bug: Label = { id: 'l1', name: 'Bug', color: 'red' };
    const l = change({ kind: 'label', keys: ['a'], add: [bug], remove: ['ui'] }, { doneAt: NOW + 100 });
    const labelled = (labels: Label[] | undefined): View => ({ boardAt: NOW, find: () => ({ ...view(NOW, { status: 'idle' }).find('a')!, labels }) });
    expect(settled(l, labelled([{ id: 'l9', name: 'UI', color: 'teal' }]), NOW + 200)).toBe(l);
    expect(settled(l, labelled([{ ...bug, id: 'there' }]), NOW + 200)).toBeNull();
    // The bar, which doesn't see labels, has nothing to wait for.
    expect(settled(l, labelled(undefined), NOW + 200)).toBeNull();
  });

  it('keeps an answer until the board shows the session past the call it was for', () => {
    const a = change({ kind: 'answer', key: 'a', since: NOW - 60_000 }, { doneAt: NOW + 100 });
    expect(settled({ ...a, doneAt: null }, view(NOW + 5_000, { status: 'working' }), NOW + 5_000)).not.toBeNull();
    // Still waiting on it, or shown from an earlier time as Claude Code's registry may say it.
    expect(settled(a, view(NOW + 500, { status: 'needs', statusSince: NOW - 60_000 }), NOW + 600)).toBe(a);
    expect(settled(a, view(NOW + 500, { status: 'needs', statusSince: NOW - 90_000 }), NOW + 600)).toBe(a);
    expect(settled(a, view(NOW + 500, { status: 'working', statusSince: NOW + 400 }), NOW + 600)).toBeNull();
    expect(settled(a, view(NOW + 500, { status: 'needs', statusSince: NOW + 400 }), NOW + 600)).toBeNull();
    // One the board never shows goes a few seconds after the engine took it, the session as the
    // board has it: what it shows may be another call it can't tell from the one answered.
    expect(settled(a, view(NOW + 5_000, { status: 'needs', statusSince: NOW - 60_000 }), NOW + 5_000)).toBe(a);
    expect(settled(a, view(NOW + 8_000, { status: 'needs', statusSince: NOW - 60_000 }), NOW + 8_200)).toBeNull();
  });

  it('marks a message taken when the board has the prompt, and lets it go a moment after its thread reads it back', () => {
    const a = send('a', { doneAt: NOW + 500 });
    const working = view(NOW, { status: 'working', statusSince: NOW + 800, lastPromptAt: NOW + 700 });
    const taken = settled(a, working, NOW + 1_000);
    expect(taken?.takenAt).toBe(NOW + 1_000);
    const read = { ...taken!, readAs: '9:0' };
    expect(settled(read, working, NOW + 3_000)).toBe(read);
    expect(settled(read, working, NOW + 7_000)).toBeNull();
  });

  it('keeps a taken message for its thread until that has read it back, however long the record takes', () => {
    // The board says the session works as soon as the prompt goes in; its record can come later.
    const working = view(NOW, { status: 'working', statusSince: NOW + 400 });
    const taken = settled(send('a', { doneAt: NOW + 500 }), working, NOW + 1_000)!;
    const waiting = settled(taken, working, NOW + 7_000)!;
    expect(waiting).toMatchObject({ takenAt: NOW + 1_000, lapsed: true });
    expect(settled(waiting, working, NOW + 60_000)).toBe(waiting);
    // It's still a prompt on its way into a new turn, but says nothing of its session any more.
    expect(startsNewTurn(waiting)).toBe(true);
    const idle = lane([session('a', 'idle', { statusSince: null })]);
    expect(lanesAhead([idle], [waiting])[0].sessions[0].status).toBe('idle');
    // With no thread open here to read it back, it goes once its session has been quiet a while.
    const quiet = view(NOW, { status: 'unread', statusSince: NOW + 90_000 });
    expect(settled(waiting, quiet, NOW + 100_000)).toBe(waiting);
    expect(settled(waiting, quiet, NOW + 90_000 + CONFIRM_MS)).toBeNull();
    expect(settled(waiting, working, NOW + 1_000 + 10 * 60_000 + 1)).toBeNull();
  });

  it('has what you said with an answer taken as soon as it went', () => {
    const no = change({ kind: 'send', key: 'a', text: 'Use the staging one', working: true, starts: false, given: 'words' }, {});
    const waits = view(NOW, { status: 'needs', statusSince: NOW - 60_000 });
    expect(settled(no, waits, NOW + 200)).toBe(no);
    expect(settled({ ...no, doneAt: NOW + 500 }, waits, NOW + 600)?.takenAt).toBe(NOW + 600);
  });

  it('keeps a taken message while the board doesn’t show its session working, a while at most', () => {
    const a = send('a', { doneAt: NOW + 500 });
    // The record has the prompt; the board still has the reply it answered.
    const before = view(NOW, { status: 'needs', statusSince: NOW - 60_000, lastPromptAt: NOW + 700 });
    const taken = { ...recorded(a, NOW + 1_000), readAs: '9:0' };
    expect(settled(a, before, NOW + 1_000)?.takenAt).toBe(NOW + 1_000);
    expect(settled(taken, before, NOW + 7_000)).toBe(taken);
    // Then the board shows the turn, or what came after it, and it goes as a taken one does.
    expect(settled(taken, view(NOW, { status: 'working', statusSince: NOW + 800 }), NOW + 7_000)).toBeNull();
    expect(settled(taken, view(NOW, { status: 'unread', statusSince: NOW + 6_000 }), NOW + 7_000)).toBeNull();
    expect(settled(taken, view(NOW, { status: 'working', statusSince: NOW + 800 }), NOW + 3_000)).toBe(taken);
    // A board that never shows it gives way once the session would have lapsed.
    expect(settled(taken, before, NOW + 1_000 + CONFIRM_MS + 1)).toBeNull();
    // One sent into a turn holds nothing: it goes a moment after it's taken.
    const into = { ...recorded(send('b', { doneAt: NOW + 500 }, true), NOW + 1_000), readAs: '9:0' };
    expect(settled(into, view(NOW, { status: 'needs', statusSince: NOW - 60_000, stalledSince: NOW - 60_000 }), NOW + 7_000)).toBeNull();
  });

  it('takes a turn started after it as its doing, for a session that wasn’t working', () => {
    const a = send('a', { doneAt: NOW + 500 });
    expect(settled(a, view(NOW, { status: 'needs', statusSince: NOW + 900 }), NOW + 1_000)?.takenAt).toBe(NOW + 1_000);
    expect(settled(a, view(NOW, { status: 'idle', statusSince: NOW - 90_000 }), NOW + 1_000)?.takenAt).toBeUndefined();
  });

  it('says a message went unseen only once the session has been quiet a while', () => {
    const a = send('a', { doneAt: NOW + 500 });
    const quiet = view(NOW, { status: 'idle', statusSince: NOW - 90_000 });
    expect(settled(a, quiet, NOW + 5_000)).toBe(a);
    const lapsed = settled(a, quiet, NOW + 500 + CONFIRM_MS);
    expect([lapsed?.lapsed, lapsed?.unconfirmed]).toEqual([true, true]);
    // One sent while it worked is taken in as it works: nothing to say while it does.
    const working = settled(send('b', { doneAt: NOW + 500 }, true), view(NOW, { status: 'working', statusSince: NOW - 90_000 }), NOW + 500 + CONFIRM_MS);
    expect([working?.lapsed, !!working?.unconfirmed]).toEqual([true, false]);
    // Nor while it's stuck mid-turn, where it waits for the step it's stuck on.
    const stuck = settled(send('c', { doneAt: NOW + 500 }, true), view(NOW, { status: 'needs', statusSince: NOW - 90_000, stalledSince: NOW - 90_000 }), NOW + 500 + CONFIRM_MS);
    expect([stuck?.lapsed, !!stuck?.unconfirmed]).toEqual([true, false]);
    const board = boardView(NOW, [[lane([session('c', 'needs', { statusSince: NOW - 90_000, stalledSince: NOW - 90_000 })])]]);
    expect(settled(send('c', { doneAt: NOW + 500 }, true), board, NOW + 500 + CONFIRM_MS)?.unconfirmed).toBeFalsy();
    // One stuck on a command its turn left in the background starts a turn on it, as an idle one does.
    const left = settled(send('d', { doneAt: NOW + 500 }), view(NOW, { status: 'needs', statusSince: NOW - 90_000, stalledSince: NOW - 90_000, background: 'acme login --device' }), NOW + 500 + CONFIRM_MS);
    expect([left?.lapsed, left?.unconfirmed]).toEqual([true, true]);
  });

  it('keeps a message its harness holds until the turn ends as queued, however long that is', () => {
    const a = send('a', { doneAt: NOW + 500 });
    // The board shows it held, though the session looks idle and did something since.
    const holding = view(NOW, { status: 'idle', statusSince: NOW + 900, queuedAt: NOW + 300 });
    const queued = settled(a, holding, NOW + 1_000);
    expect([queued?.queued, queued?.takenAt]).toEqual([true, undefined]);
    expect(settled(queued!, holding, NOW + 1_000)).toBe(queued);
    expect(settled(queued!, holding, NOW + 60 * 60_000)).toBe(queued);
    // One held from before it was sent is another message.
    expect(settled(a, view(NOW, { status: 'working', queuedAt: NOW - 5_000 }), NOW + 1_000)?.queued).toBeUndefined();
    // Out of the queue as the turn ends, it shows as sent until its thread reads it back.
    const sent = settled(queued!, view(NOW, { status: 'working', lastPromptAt: NOW + 30 * 60_000 }), NOW + 30 * 60_000);
    expect([sent?.queued, sent?.takenAt]).toEqual([false, NOW + 30 * 60_000]);
    expect(settled(sent!, view(NOW, { status: 'working' }), NOW + 31 * 60_000)).not.toBeNull();
    expect(settled({ ...sent!, readAs: '9:0' }, view(NOW, { status: 'working' }), NOW + 31 * 60_000)).toBeNull();
    // Dropped there, the same: the record never has it.
    const dropped = settled(queued!, view(NOW, { status: 'idle', statusSince: NOW + 900 }), NOW + 2_000);
    expect(dropped?.takenAt).toBe(NOW + 2_000);
  });

  it('doesn’t take one the session has for held as a later one is, where the harness lists none', () => {
    // Antigravity's command line says only when the latest it holds came.
    const later = view(NOW, { status: 'working', statusSince: NOW + 400, lastPromptAt: NOW + 700, queuedAt: NOW + 3_000 });
    const taken = recorded(send('a', { doneAt: NOW + 500 }), NOW + 1_000);
    expect(settled(taken, later, NOW + 3_100)).toBe(taken);
    const read = { ...taken, readAs: '9:0' };
    expect(settled(read, later, NOW + 3_100)).toBe(read);
    expect(settled(send('b', { at: NOW + 3_000, doneAt: NOW + 3_050 }, true), later, NOW + 3_100)?.queued).toBe(true);
  });

  it('keeps a message queued while the board lists the id it went under, and no other', () => {
    const q = (id: string, at: number) => ({ id, at, text: id });
    const a = send('a', { doneAt: NOW + 500, queuedAs: 'q-a' });
    // Not yet listed: the queue is read a moment after the send.
    expect(settled(a, view(NOW, { status: 'working' }), NOW + 1_000)?.queued).toBeUndefined();
    const listing = view(NOW, { status: 'working', queuedAt: NOW + 300, queued: [q('q-a', NOW + 300)] });
    const queued = settled(a, listing, NOW + 1_000);
    expect([queued?.queued, queued?.takenAt]).toEqual([true, undefined]);
    expect(settled(queued!, listing, NOW + 60 * 60_000)).toBe(queued);
    // Taken out to go in, while one queued after it waits: out of the queue.
    const after = view(NOW, { status: 'working', queuedAt: NOW + 9_000, queued: [q('q-b', NOW + 9_000)] });
    expect(settled(queued!, after, NOW + 10_000)?.takenAt).toBe(NOW + 10_000);
    // One sent into the turn (Send now) isn't queued by one queued after it.
    const now = send('a', { doneAt: NOW + 500 });
    expect(settled(now, after, NOW + 10_000)?.queued).toBeUndefined();
  });

  it('shows a held message sent into the turn as sent until the record has it, however long its next step takes', () => {
    const q = (id: string, at: number) => ({ id, at, text: id });
    const a = change({ kind: 'send', key: 'a', text: 'q-a', working: true, starts: false, steers: 'q-a' }, { doneAt: NOW + 500 });
    // The board lists it a moment longer, until the queue is read again: it isn't held for that.
    const listed = settled(a, view(NOW, { status: 'working', queuedAt: NOW - 60_000, queued: [q('q-a', NOW - 60_000)] }), NOW + 1_000);
    expect(listed?.queued).toBeUndefined();
    // The turn takes it in at its next step, which can be a while: still sent, not unseen.
    const waiting = settled(listed!, view(NOW, { status: 'working' }), NOW + 40_000);
    expect([waiting?.lapsed, !!waiting?.unconfirmed, waiting?.takenAt]).toEqual([true, false, undefined]);
    expect(settled(waiting!, view(NOW, { status: 'working', lastPromptAt: NOW + 38_000 }), NOW + 41_000)?.takenAt).toBe(NOW + 41_000);
  });

  it('leaves a queued message as it was where the view can’t see the queue', () => {
    const queued = settled(send('a', { doneAt: NOW + 500 }), view(NOW, { status: 'working', queuedAt: NOW + 300 }), NOW + 1_000)!;
    // The bar's view has no queue, and doesn't know when the session was last sent a prompt.
    const bar: View = { boardAt: NOW, find: () => ({ title: 'Title', status: 'idle', statusSince: NOW + 900, lastPromptAt: null, archived: false, asks: false, snoozedUntil: null, quiet: false, queuedAt: undefined }) };
    expect(settled(queued, bar, NOW + 2_000)).toBe(queued);
  });

  it('shows a message queued again when the send at the turn’s end fails and puts it back', () => {
    const queued = settled(send('a', { doneAt: NOW + 500 }), view(NOW, { status: 'working', queuedAt: NOW + 300 }), NOW + 1_000)!;
    const flushing = settled(queued, view(NOW, { status: 'working', lastPromptAt: NOW + 60_000 }), NOW + 60_000)!;
    expect([flushing.queued, flushing.takenAt]).toEqual([false, NOW + 60_000]);
    const back = settled(flushing, view(NOW, { status: 'working', lastPromptAt: NOW + 60_000, queuedAt: NOW + 300 }), NOW + 61_000);
    expect([back?.queued, back?.takenAt]).toEqual([true, undefined]);
    expect(settled(back!, view(NOW, { status: 'working', lastPromptAt: NOW + 60_000, queuedAt: NOW + 300 }), NOW + 70_000)).toBe(back);
  });

  it('drops a queued send immediately when returned to the reply box on stop or error', () => {
    const q = (id: string, at: number) => ({ id, at, text: id });
    const a = send('a', { doneAt: NOW + 500, queuedAs: 'acp-q-1' });
    const held = settled(a, view(NOW, { status: 'working', queuedAt: NOW + 300, queued: [q('acp-q-1', NOW + 300)] }), NOW + 1_000)!;
    expect(held.queued).toBe(true);
    // Stop or error moves acp-q-1 into returnedQueued: settled drops it at once without flashing Sent.
    expect(settled(held, view(NOW, { status: 'idle', returnedQueued: [q('acp-q-1', NOW + 300)] }), NOW + 2_000)).toBeNull();
    // Even if Stop arrived before any board showed it held, returnedQueued drops it immediately.
    expect(settled(a, view(NOW, { status: 'error', returnedQueued: [q('acp-q-1', NOW + 300)] }), NOW + 600)).toBeNull();
  });
});

describe('barAhead', () => {
  const item = (key: string, group: BarItem['group'], since: number, extra: Partial<BarItem> = {}): BarItem => fx.barItem({ key, group, since, ...extra });
  const feed = (items: BarItem[], recent: BarRecent[] = [], snoozed: BarSnoozed[] = []): BarFeed => fx.barFeed({ items, recent, snoozed, logoStatus: 'needs' });

  it('takes pills marked seen off the bar, but not a permission prompt', () => {
    const f = barAhead(feed([item('p', 'needs', NOW), item('q', 'needs', NOW, { asks: true }), item('u', 'unread', NOW), item('c', 'needs', NOW, { status: 'error', cutOff: NOW - 60_000 })]), [change({ kind: 'seen', keys: ['p', 'q', 'u', 'c'] })]);
    expect(f.items.map((i) => i.key)).toEqual(['p']);
  });

  it('keeps what waits on you the latest first when the bar does, and Working the longest', () => {
    const items = [item('u2', 'unread', NOW - 5), item('u1', 'unread', NOW - 10), item('w1', 'working', NOW - 9), item('w2', 'working', NOW - 5), item('x', 'needs', NOW - 1)];
    const order = (f: BarFeed) => barAhead(f, [send('x', { at: NOW + 1 })]).items.map((i) => i.key);
    expect(order({ ...feed(items), queueNewest: true })).toEqual(['u2', 'u1', 'w1', 'w2', 'x']);
    expect(order(feed(items))).toEqual(['u1', 'u2', 'w1', 'w2', 'x']);
  });

  it('keeps the turns that are only yours to read after the ones that want something', () => {
    const items = [item('u', 'unread', NOW - 50), item('done', 'unread', NOW - 90, { finished: true }), item('later', 'unread', NOW - 5, { finished: true }), item('x', 'needs', NOW - 1)];
    const order = (f: BarFeed) => barAhead(f, [send('x', { at: NOW + 1 })]).items.map((i) => i.key);
    expect(order(feed(items))).toEqual(['u', 'done', 'later', 'x']);
    expect(order({ ...feed(items), queueNewest: true })).toEqual(['u', 'later', 'done', 'x']);
  });

  it('takes a page up as you answer or write to its session, and the mark’s color with it', () => {
    const page = { at: NOW - 9_000, kind: 'paged' as const, agent: true };
    const f = feed([item('p', 'needs', NOW - 9_000, { status: 'needs', paged: page, raised: page })]);
    for (const c of [change({ kind: 'answer', key: 'p', since: NOW }), send('p')]) {
      const out = barAhead(f, [c]);
      expect([out.items[0].group, out.items[0].paged, out.items[0].raised, out.logoStatus]).toEqual(['working', undefined, undefined, 'working']);
    }
  });

  it('moves a session sent a message to the end of Working, and colors the mark', () => {
    const f = barAhead(feed([item('u', 'unread', NOW - 10), item('w', 'working', NOW - 5)], [{ ...item('r', 'working', NOW - 99), group: 'recent', status: 'idle' }]), [send('u', { at: NOW + 1 }), send('r')]);
    expect(f.items.map((i) => [i.key, i.group])).toEqual([
      ['w', 'working'],
      ['r', 'working'],
      ['u', 'working'],
    ]);
    expect(f.recent).toEqual([]);
    expect(f.logoStatus).toBe('working');
    // A send queued behind an open turn does not move a needs pill into Working.
    const held = feed([item('p', 'needs', NOW - 10)]);
    expect(barAhead(held, [send('p', { doneAt: NOW + 100, queuedAs: 'acp-q-1' })])).toBe(held);
    expect(barAhead(held, [send('p', { doneAt: NOW + 100, queued: true })])).toBe(held);
    // Taken, it stays on Working until the feed shows it at a status it came to since.
    const taken = send('n', { doneAt: NOW + 100, takenAt: NOW + 300 });
    expect(barAhead(feed([item('n', 'needs', NOW - 50, { asks: true })]), [taken]).items.map((i) => i.group)).toEqual(['working']);
    expect(barAhead(feed([item('n', 'needs', NOW + 900, { asks: true })]), [taken]).items.map((i) => i.group)).toEqual(['needs']);
  });

  it('moves a session whose call was answered to Working, but not one asked about since', () => {
    const f = feed([item('n', 'needs', NOW - 50), item('m', 'needs', NOW + 10)]);
    const out = barAhead(f, [change({ kind: 'answer', key: 'n', since: NOW - 50 }), change({ kind: 'answer', key: 'm', since: NOW - 50 })]);
    expect(out.items.map((i) => [i.key, i.group, i.since])).toEqual([
      ['m', 'needs', NOW + 10],
      ['n', 'working', NOW],
    ]);
  });

  it('moves a snoozed session whose call was answered to Working, its snooze kept', () => {
    const z = { ...item('z', 'needs', NOW - 9), group: 'snoozed' as const, snoozedUntil: NOW + 3_600_000 };
    const out = barAhead(feed([item('w', 'working', NOW - 50)], [], [z]), [change({ kind: 'answer', key: 'z', since: NOW - 9 })]);
    expect(out.items.map((i) => [i.key, i.group, i.status, i.snoozedUntil])).toEqual([
      ['w', 'working', 'working', null],
      ['z', 'working', 'working', NOW + 3_600_000],
    ]);
    expect(out.snoozed).toEqual([]);
  });

  it('keeps Needs you a queue, and takes a session you send to off the snoozed ones', () => {
    const f = feed([item('n2', 'needs', NOW - 5), item('n1', 'needs', NOW - 50), item('u', 'unread', NOW)], [], [{ ...item('z', 'needs', NOW - 9), group: 'snoozed', snoozedUntil: NOW + 3_600_000 }]);
    const out = barAhead(f, [change({ kind: 'seen', keys: ['u'] }), send('z')]);
    expect(out.items.map((i) => i.key)).toEqual(['n1', 'n2', 'z']);
    expect(out.snoozed).toEqual([]);
  });

  it('moves a snoozed session to the snoozed pill, and a woken one back', () => {
    const z: BarSnoozed = { ...item('z', 'needs', NOW - 9), group: 'snoozed', status: 'idle', snoozedUntil: NOW + 3_600_000 };
    const f = feed([item('n', 'needs', NOW - 50), item('w', 'working', NOW)], [], [z]);
    const out = barAhead(f, [change({ kind: 'snooze', keys: ['n', 'w'], until: NOW + 900_000 }), change({ kind: 'snooze', keys: ['z'], until: null })]);
    // A working session stays on Working; a woken one with nothing to show is Your turn.
    expect(out.items.map((i) => [i.key, i.group, i.status])).toEqual([
      ['z', 'unread', 'unread'],
      ['w', 'working', 'working'],
    ]);
    expect(out.snoozed.map((i) => [i.key, i.snoozedUntil])).toEqual([['n', NOW + 900_000]]);
  });

  it('moves a session set aside to Working, drawn waiting since it was set aside', () => {
    const f = feed([item('n', 'needs', NOW - 50), item('q', 'needs', NOW - 40), item('u', 'unread', NOW)]);
    const out = barAhead(f, [change({ kind: 'aside', keys: ['q', 'u'] })]);
    expect(out.items.map((i) => [i.key, i.group, i.status, !!i.waiting, i.since])).toEqual([
      ['n', 'needs', 'needs', false, NOW - 50],
      ['u', 'unread', 'unread', false, NOW],
      ['q', 'working', 'working', true, NOW],
    ]);
  });

  it('takes a quieted session’s finished turn off the bar, but not what needs you', () => {
    const f = barAhead(feed([item('n', 'needs', NOW - 50), item('u', 'unread', NOW), item('w', 'working', NOW)]), [change({ kind: 'quiet', keys: ['n', 'u', 'w'], quiet: true })]);
    expect(f.items.map((i) => i.key)).toEqual(['n', 'w']);
    expect(f.logoStatus).toBe('needs');
    // Quieted and then made heard again, it stays until the engine's feed says.
    const back = barAhead(feed([item('u', 'unread', NOW)]), [change({ kind: 'quiet', keys: ['u'], quiet: true }), change({ kind: 'quiet', keys: ['u'], quiet: false })]);
    expect(back.items.map((i) => i.key)).toEqual(['u']);
  });

  it('puts a pill moved to the top first in its group on the bar', () => {
    const f = barAhead(feed([item('n', 'needs', NOW - 50), item('a', 'unread', NOW - 40), item('b', 'unread', NOW)]), [change({ kind: 'raise', keys: ['b'], raised: true })]);
    expect(f.items.map((i) => [i.key, !!i.raised])).toEqual([
      ['n', false],
      ['b', true],
      ['a', false],
    ]);
    // A recent one, its turn seen, is Your turn again, and a snoozed one is woken, both first.
    const recent = { ...item('r', 'working', NOW - 99, { status: 'idle' }), group: 'recent' as const };
    const snoozed = { ...item('z', 'needs', NOW - 9), group: 'snoozed' as const, snoozedUntil: NOW + 3_600_000 };
    const out = barAhead(feed([item('n', 'needs', NOW - 50), item('a', 'unread', NOW - 40)], [recent], [snoozed]), [change({ kind: 'raise', keys: ['r', 'z'], raised: true })]);
    expect(out.items.map((i) => [i.key, i.group, !!i.raised])).toEqual([
      ['z', 'needs', true],
      ['n', 'needs', false],
      ['r', 'unread', true],
      ['a', 'unread', false],
    ]);
    expect([out.recent.length, out.snoozed.length]).toEqual([0, 0]);
    // Seen after it was moved up, it's taken up: back where it was.
    // Urgent goes after your own move and ahead of the rest of its group.
    const marked = barAhead(feed([item('a', 'unread', NOW - 40), item('b', 'unread', NOW - 30), item('c', 'unread', NOW)]), [change({ kind: 'urgent', keys: ['b', 'c'], urgent: true }), change({ kind: 'raise', keys: ['c'], raised: true })]);
    expect(marked.items.map((i) => [i.key, !!i.urgent, !!i.raised])).toEqual([
      ['c', true, true],
      ['b', true, true],
      ['a', false, false],
    ]);
    const taken = barAhead(feed([], [recent]), [change({ kind: 'raise', keys: ['r'], raised: true }), change({ kind: 'seen', keys: ['r'] })]);
    expect([taken.items.length, taken.recent.map((i) => i.key)]).toEqual([0, ['r']]);
    // Moved up after it was seen, a pill is still there.
    const again = barAhead(feed([item('a', 'unread', NOW - 40)]), [change({ kind: 'seen', keys: ['a'] }), change({ kind: 'raise', keys: ['a'], raised: true })]);
    expect(again.items.map((i) => [i.key, !!i.raised])).toEqual([['a', true]]);
  });

  it('names a renamed session’s pill wherever it is on the bar', () => {
    const f = feed([item('n', 'needs', NOW - 5)], [{ ...item('r', 'working', NOW - 99), group: 'recent' }], [{ ...item('z', 'needs', NOW - 9), group: 'snoozed', snoozedUntil: NOW + 3_600_000 }]);
    const out = barAhead(f, ['n', 'r', 'z'].map((key) => change({ kind: 'rename', key, title: `Named ${key}` })));
    expect([out.items[0].title, out.recent[0].title, out.snoozed[0].title]).toEqual(['Named n', 'Named r', 'Named z']);
    expect(barAhead(f, [change({ kind: 'rename', key: 'n', title: 'n' })])).toBe(f);
  });

  it('takes a snoozed review off the bar, and the mark with it', () => {
    const f = { ...feed([item('w', 'working', NOW)]), reviews: [fx.barReview({ key: 'o/r#1' }), fx.barReview({ key: 'o/r#2' })] };
    const one = barAhead(f, [change({ kind: 'review-snooze', keys: ['o/r#1'], until: NOW + 900_000 })]);
    expect(one.reviews.map((r) => r.key)).toEqual(['o/r#2']);
    expect(one.logoStatus).toBe('needs');
    const both = barAhead(f, [change({ kind: 'review-snooze', keys: ['o/r#1', 'o/r#2'], until: NOW + 900_000 })]);
    expect(both.reviews).toEqual([]);
    expect(both.logoStatus).toBe('working');
  });

  it('keeps a merge of yours on the bar that was only commented on', () => {
    const f = { ...feed([item('w', 'working', NOW)]), reviews: [fx.barReview({ key: 'o/r#1', merge: true })] };
    expect(barAhead(f, [change({ kind: 'pr-review', key: 'o/r#1', verdict: 'comment', commit: null })]).reviews.map((r) => r.key)).toEqual(['o/r#1']);
  });

  it('takes a review given here off the bar', () => {
    const f = { ...feed([item('w', 'working', NOW)]), reviews: [fx.barReview({ key: 'o/r#1' }), fx.barReview({ key: 'o/r#2' })] };
    const out = barAhead(f, [change({ kind: 'pr-review', key: 'o/r#1', verdict: 'approve', commit: null })]);
    expect([out.reviews.map((r) => r.key), out.logoStatus]).toEqual([['o/r#2'], 'needs']);
  });

  it('takes a review merged here off the bar', () => {
    const f = { ...feed([item('w', 'working', NOW)]), reviews: [fx.barReview({ key: 'o/r#1' }), fx.barReview({ key: 'o/r#2' })] };
    const out = barAhead(f, [change({ kind: 'pr-merge', key: 'o/r#2' })]);
    expect(out.reviews.map((r) => r.key)).toEqual(['o/r#1']);
  });

  it('hands back the same feed when nothing applies', () => {
    const f = feed([item('w', 'working', NOW)]);
    expect(barAhead(f, [change({ kind: 'archive', key: 'x', archived: true })])).toBe(f);
  });
});

describe('fromCodealong', () => {
  it('words Codealong’s line as the engine does', () => {
    const marks = readFileSync(fileURLToPath(new URL('../src-tauri/crates/core/src/marks.rs', import.meta.url)), 'utf8');
    expect(marks).toContain(`const HEADER_OPENS: &str = "${CODEALONG_HEADER_OPENS}";`);
    expect(marks).toContain(`const OUT_LOUD: &str = "${CODEALONG_OUT_LOUD}";`);
    expect(fromCodealong(`${CODEALONG_OUT_LOUD}\nHeard, line 3`)).toBe(true);
    expect(marks).toContain(`const GIVEN_OPENS: &str = "${CODEALONG_GIVEN_OPENS}";`);
    expect(marks).toContain(`const GIVEN_ENDS: &str = "${CODEALONG_GIVEN_ENDS}";`);
    expect(fromCodealong(`${CODEALONG_GIVEN_OPENS}bot:triage, answering its ask for you${CODEALONG_GIVEN_ENDS}\nYes, go ahead.`)).toBe(true);
    // A prompt of yours that only starts as the line does is yours.
    expect(fromCodealong(`${CODEALONG_GIVEN_OPENS}me: approved`)).toBe(false);
    expect(marks).toContain(`const HEADER_ENDS: &str = "${CODEALONG_HEADER_ENDS}";`);
    expect(marks).toContain(`"${BY_CODEALONG} No session sent it either`);
    expect(marks).toContain(`"${BY_CODEALONG}",`);
  });
});

describe('sendAhead', () => {
  beforeEach(() => {
    api.sendToSession.mockReset();
    writeDraft('s', '');
  });

  it('puts a message that didn’t go back in the box, with the ones after it, in order', async () => {
    let fail: (e: Error) => void = () => {};
    api.sendToSession.mockImplementationOnce(() => new Promise((_, reject) => (fail = reject)));
    const s = session('s', 'idle');
    const one = sendAhead(s, 'First');
    const two = sendAhead(s, 'Second');
    writeDraft('s', 'Typed since');
    await vi.waitFor(() => expect(api.sendToSession).toHaveBeenCalled());
    fail(new Error('Its terminal is gone.'));
    await expect(one).rejects.toThrow('Its terminal is gone.');
    await expect(two).rejects.toThrow('Its terminal is gone.');
    expect(api.sendToSession).toHaveBeenCalledTimes(1);
    expect(readDraft('s')).toBe('First\n\nSecond\n\nTyped since');
  });

  it('restores queued toDraft replies in order when an earlier toDraft: false send fails', async () => {
    let fail: (e: Error) => void = () => {};
    api.sendToSession.mockImplementationOnce(() => new Promise((_, reject) => (fail = reject)));
    const s = session('s', 'idle');
    const first = sendAhead(s, 'No-draft prompt', { toDraft: false });
    const second = sendAhead(s, 'First reply');
    const third = sendAhead(s, 'Second reply');
    writeDraft('s', 'Typed since');
    await vi.waitFor(() => expect(api.sendToSession).toHaveBeenCalledTimes(1));
    fail(new Error('Account is turned off.'));
    await expect(first).rejects.toThrow('Account is turned off.');
    await expect(second).rejects.toThrow('Account is turned off.');
    await expect(third).rejects.toThrow('Account is turned off.');
    expect(api.sendToSession).toHaveBeenCalledTimes(1);
    expect(readDraft('s')).toBe('First reply\n\nSecond reply\n\nTyped since');
  });

  it('stops showing a message its bot took instead, sent or resumed with, and says where it went', async () => {
    api.resumeSession.mockReset();
    api.emitAhead.mockClear();
    const toBot = { message: 'Atlas has gone on in a new session since this one, so it takes this there.', opened: false, toBot: true };
    api.sendToSession.mockResolvedValueOnce(toBot);
    await expect(sendAhead(session('s', 'idle'), 'Can you check the service health?')).resolves.toEqual(toBot);
    api.resumeSession.mockResolvedValueOnce(toBot);
    await expect(sendAhead(session('r', 'idle', { live: false }), 'And the disk?', { resume: { place: 'terminal', model: null, effort: null } })).resolves.toEqual(toBot);
    expect(api.resumeSession).toHaveBeenCalledWith('r', { place: 'terminal', model: null, effort: null }, 'And the disk?');
    // One that went to the session itself waits for its record to show it.
    api.sendToSession.mockResolvedValueOnce({ message: 'Sent.', opened: false });
    await sendAhead(session('t', 'idle'), 'Hello');
    const events = api.emitAhead.mock.calls.map(([e]) => e as { put?: Ahead; drop?: string });
    const idOf = (text: string) => events.find((e) => e.put?.change.kind === 'send' && e.put.change.text === text)?.put?.id;
    const dropped = (text: string) => events.some((e) => e.drop !== undefined && e.drop === idOf(text));
    expect([dropped('Can you check the service health?'), dropped('And the disk?'), dropped('Hello')]).toEqual([true, true, false]);
    // Every window says where it went, the peek and the notch too.
    expect(sentWorthSaying(toBot)).toBe(true);
  });

  it('sends messages to one session one after another', async () => {
    const order: string[] = [];
    api.sendToSession.mockImplementation(async (_key: string, text: string) => {
      order.push(text);
      return { message: 'Sent.', opened: false };
    });
    const s = session('s', 'idle');
    await Promise.all([sendAhead(s, 'One'), sendAhead(s, 'Two')]);
    expect(order).toEqual(['One', 'Two']);
  });

  it('marks a send to a session waiting on approval as working so the approval stays visible', async () => {
    api.emitAhead.mockClear();
    api.sendToSession.mockResolvedValueOnce({ message: 'Queued.', opened: false, queued: 'acp-q-1' });
    await sendAhead(session('p', 'needs', { hosted: true, need: 'approval' }), 'Skip looking at ramp');
    api.sendToSession.mockResolvedValueOnce({ message: 'Sent.', opened: false });
    await sendAhead(session('q', 'needs', { hosted: true, asks: true, need: 'reply' }), 'Use option A');
    const puts = api.emitAhead.mock.calls.map(([e]) => (e as { put?: Ahead }).put).filter((p): p is Ahead => p?.change.kind === 'send');
    const approvalSend = puts.find((p) => p.change.kind === 'send' && p.change.key === 'p');
    const replySend = puts.find((p) => p.change.kind === 'send' && p.change.key === 'q');
    expect(approvalSend?.change.kind === 'send' && approvalSend.change.working).toBe(true);
    expect(replySend?.change.kind === 'send' && replySend.change.working).toBe(false);
  });
});

describe('steerAhead', () => {
  beforeEach(() => api.sessionSteer.mockReset());

  it('asks the engine for the held message by its id, and says why it didn’t go', async () => {
    const m = { id: 'u2', at: NOW - 60_000, text: 'And the docs' };
    api.sessionSteer.mockResolvedValueOnce('Sent to “Task a” now.');
    await expect(steerAhead(session('a', 'working'), m)).resolves.toBe('Sent to “Task a” now.');
    expect(api.sessionSteer).toHaveBeenCalledWith('a', 'u2');
    api.sessionSteer.mockRejectedValueOnce(new Error('Codex didn’t take it into the turn.'));
    await expect(steerAhead(session('b', 'working'), m)).rejects.toThrow('Codex didn’t take it into the turn.');
  });
});

describe('unqueueAhead', () => {
  beforeEach(() => api.sessionUnqueue.mockReset());

  it('asks the engine to take out the held message by its id, and says why it wasn’t', async () => {
    const m = { id: 'u2', at: NOW - 60_000, text: 'And the docs' };
    api.sessionUnqueue.mockResolvedValueOnce({ message: 'Took it out of what “Task a” holds: it won’t be sent.' });
    await expect(unqueueAhead(session('a', 'working'), m)).resolves.toBe('Took it out of what “Task a” holds: it won’t be sent.');
    expect(api.sessionUnqueue).toHaveBeenCalledWith('a', 'u2');
    api.sessionUnqueue.mockRejectedValueOnce(new Error('Claude Code doesn’t hold that message any more.'));
    await expect(unqueueAhead(session('b', 'working'), m)).rejects.toThrow('Claude Code doesn’t hold that message any more.');
  });

  it('goes once the board no longer lists it as held', () => {
    const a: Ahead = { id: 'x', change: { kind: 'unqueue', key: 'a', id: 'u2' }, at: NOW, doneAt: NOW + 500, shownAt: null };
    const view = (queued: string[]): View => ({ boardAt: NOW + 1000, find: (k) => (k === 'a' ? { title: 'Task a', status: 'working', statusSince: NOW, lastPromptAt: null, archived: false, asks: false, snoozedUntil: null, quiet: false, queuedAt: NOW, queued } : undefined) });
    expect(settled(a, view(['u1', 'u2']), NOW + 1000)).toBe(a);
    expect(settled(a, view(['u1', 'new-u3']), NOW + 1000)).toBeNull();
    expect(settled({ ...a, doneAt: null }, view(['u1']), NOW + 1000)).not.toBeNull();
  });
});

describe('heldWords', () => {
  const m = (text: string) => ({ id: 'u2', at: NOW, text });

  it('takes yours as you wrote it, what it came with too, and another’s as listed', () => {
    const yours: Ahead = { id: 'x', change: { kind: 'send', key: 'a', text: 'See this\n\n![shot](images/a.png)', working: true, starts: false }, at: NOW, doneAt: NOW, shownAt: null, queuedAs: 'u2' };
    expect(heldWords([yours], m('See this'))).toBe('See this\n\n![shot](images/a.png)');
    expect(heldWords([yours], m('[Pasted text #1 +40 lines]'))).toBe('See this\n\n![shot](images/a.png)');
    expect(heldWords([{ ...yours, queuedAs: 'u1' }], m('And the docs'))).toBe('And the docs');
    expect(heldWords([], m('And the docs'))).toBe('And the docs');
  });

  it('has none where what’s listed only names part of it', () => {
    for (const text of ['keep [Pasted text #1 +40 lines]', 'see [Image #1]', 'long [...Truncated text #2 +9 lines]']) expect(heldWords([], m(text))).toBeNull();
    expect(heldWords([], m('a list like [1] stays'))).toBe('a list like [1] stays');
  });
});

describe('renameAhead', () => {
  beforeEach(() => api.renameSession.mockReset());

  it('hands the engine the name as typed, and says why when the harness didn’t take it', async () => {
    api.renameSession.mockResolvedValueOnce(NOW);
    await renameAhead({ key: 's' }, 'Use `vitest` for `ahead`');
    expect(api.renameSession).toHaveBeenCalledWith('s', 'Use `vitest` for `ahead`');
    api.renameSession.mockRejectedValueOnce(new Error("OpenCode's service isn't running."));
    await expect(renameAhead({ key: 't' }, 'Other')).rejects.toThrow("OpenCode's service isn't running.");
  });

  it('names a bot on another machine in its settings there first, and one here with its session', async () => {
    const bot = { id: '@mini:b-1', slug: 'patrol', name: 'Patrol', n: 1, current: true, paused: false };
    api.renameSession.mockResolvedValue(NOW);
    api.botSettings.mockResolvedValue({ id: bot.id, name: 'Patrol', prompt: 'Watch.' });
    await renameAhead({ key: '@mini:s', bot }, 'The `api` lookout');
    expect(api.botSettings.mock.calls).toEqual([[bot.id], [bot.id, { id: bot.id, name: 'The `api` lookout', prompt: 'Watch.' }]]);
    // Its session can't be named (a stopped Codex one, say): the bot is all the same.
    api.renameSession.mockRejectedValueOnce(new Error('It isn’t running.'));
    await renameAhead({ key: '@mini:s', bot }, 'Lookout');
    api.renameSession.mockClear();
    api.botSettings.mockClear();
    await renameAhead({ key: 's', bot: { ...bot, id: 'b-1' } }, 'Lookout');
    // An earlier session of a bot's is named by itself.
    await renameAhead({ key: '@mini:old', bot: { ...bot, current: false } }, 'Lookout');
    expect(api.botSettings).not.toHaveBeenCalled();
    expect(api.renameSession).toHaveBeenCalledTimes(2);
  });
});

describe('answerAhead', () => {
  beforeEach(() => api.sessionAnswer.mockReset());

  it('hands the engine the answer, and says why it didn’t go', async () => {
    api.sessionAnswer.mockResolvedValueOnce('Allowed Bash(npm test).');
    await expect(answerAhead(session('a', 'needs'), 'ask-1', 'allow')).resolves.toBe('Allowed Bash(npm test).');
    expect(api.sessionAnswer).toHaveBeenCalledWith('a', 'ask-1', 'allow', undefined, undefined);
    api.sessionAnswer.mockRejectedValueOnce(new Error('It isn’t waiting on that any more.'));
    await expect(answerAhead(session('a', 'needs'), 'ask-2', 'deny', undefined, 'Use pnpm')).rejects.toThrow('It isn’t waiting on that any more.');
    expect(api.sessionAnswer).toHaveBeenLastCalledWith('a', 'ask-2', 'deny', undefined, 'Use pnpm');
  });
});

describe('reviewAhead', () => {
  beforeEach(() => api.reviewPr.mockReset());

  it('hands the engine the review, and says why GitHub refused it', async () => {
    api.reviewPr.mockResolvedValueOnce({ draft: 2 });
    await expect(reviewAhead({ key: 'o/r#7', repoSlug: 'o/r', number: 7 }, 'comment', 'Looks fine', true)).resolves.toEqual({ draft: 2 });
    expect(api.reviewPr).toHaveBeenCalledWith('o/r', 7, 'comment', 'Looks fine', true);
    api.reviewPr.mockRejectedValueOnce(new Error('Can not approve your own pull request.'));
    await expect(reviewAhead({ key: 'o/r#8', repoSlug: 'o/r', number: 8 }, 'approve', '')).rejects.toThrow('your own pull request');
  });
});

describe('mergeAhead', () => {
  beforeEach(() => api.mergePr.mockReset());
  const pr = { key: 'o/r#7', repoSlug: 'o/r', number: 7 };
  const merge = { op: 'merge' as const, head: 'abc', method: 'squash' as const, title: 'Add teams (#7)', body: '', email: null, deleteBranch: null };

  it('hands the engine the merge, and what GitHub couldn’t do after', async () => {
    api.mergePr.mockResolvedValueOnce({ note: 'Merged #7, but couldn’t delete its branch: gone', shownAt: NOW });
    await expect(mergeAhead(pr, 'PR_7', merge)).resolves.toBe('Merged #7, but couldn’t delete its branch: gone');
    expect(api.mergePr).toHaveBeenCalledWith('o/r', 7, 'PR_7', merge, undefined, { end: [], keep: [] });
  });

  it('has the engine mark a session done with the merge, for Merge and done…', async () => {
    const answer = { note: null, shownAt: NOW, done: { done: true, message: 'Done with “Fix it”: it’s archived.', at: NOW } };
    api.mergePr.mockResolvedValueOnce(answer);
    await expect(mergeDoneAhead(pr, 'PR_7', merge, 'claude:c:1')).resolves.toEqual(answer);
    expect(api.mergePr).toHaveBeenCalledWith('o/r', 7, 'PR_7', merge, 'claude:c:1', { end: [], keep: [] });
    // Its helpers whose work isn't over go as the dialog's box chose for them.
    api.mergePr.mockResolvedValueOnce(answer);
    await mergeDoneAhead(pr, 'PR_7', merge, 'claude:c:1', { end: ['codex:codex:h'], keep: [] });
    expect(api.mergePr).toHaveBeenLastCalledWith('o/r', 7, 'PR_7', merge, 'claude:c:1', { end: ['codex:codex:h'], keep: [] });
    api.mergePr.mockRejectedValueOnce(new Error('Couldn’t merge #7: Head branch was modified.'));
    await expect(mergeDoneAhead(pr, 'PR_7', merge, 'claude:c:1')).rejects.toThrow('Head branch was modified.');
  });

  it('shows the session done with the PR merged as it’s asked, and both back where GitHub refuses it', async () => {
    const told = () => (api.emitAhead.mock.calls as unknown as [{ put?: Ahead }][]).map(([e]) => (e.put ? `${e.put.change.kind}${e.put.doneAt ? ' kept' : ''}` : 'back'));
    const asked = (answer: Promise<unknown>) => {
      api.emitAhead.mockClear();
      api.mergePr.mockReturnValueOnce(answer);
      return mergeDoneAhead(pr, 'PR_7', merge, 'claude:c:1');
    };
    let refuse = (_: Error) => {};
    const refused = asked(new Promise((_, no) => (refuse = no)));
    expect(told()).toEqual(['seen', 'archive', 'pr-merge']);
    refuse(new Error('Couldn’t merge #7: Head branch was modified.'));
    await expect(refused).rejects.toThrow('Head branch was modified.');
    expect(told().slice(3)).toEqual(['back', 'back', 'back']);

    await asked(Promise.resolve({ note: null, shownAt: NOW, done: { done: true, message: 'Done.', at: NOW } }));
    expect(told().slice(3)).toEqual(['pr-merge kept', 'seen kept', 'archive kept']);
    // Merged, but the engine didn't mark it done: only the merge stays.
    await asked(Promise.resolve({ note: null, shownAt: NOW, doneError: 'That session isn’t on the board any more.' }));
    expect(told().slice(3)).toEqual(['pr-merge kept', 'back', 'back']);
  });

  it('says why GitHub refused it', async () => {
    api.mergePr.mockRejectedValueOnce(new Error('Couldn’t merge #7: Head branch was modified.'));
    await expect(mergeAhead(pr, 'PR_7', merge)).rejects.toThrow('Head branch was modified.');
  });

  it('hands on what else the box does as it is', async () => {
    api.mergePr.mockResolvedValueOnce({ note: null, shownAt: null });
    await expect(mergeAhead(pr, 'PR_7', { op: 'ready' })).resolves.toBeNull();
    expect(api.mergePr).toHaveBeenCalledWith('o/r', 7, 'PR_7', { op: 'ready' });
  });
});

describe('sentWorthSaying', () => {
  it('says how a send went only when it went otherwise than typed, or may not have gone in', () => {
    const typed = { message: 'Typed into “Fix it” in Ghostty.', opened: false };
    expect(sentWorthSaying(typed)).toBe(false);
    expect(sentWorthSaying({ ...typed, fellBack: false, uncertain: false })).toBe(false);
    expect(sentWorthSaying({ ...typed, opened: true })).toBe(true);
    expect(sentWorthSaying({ ...typed, fellBack: true })).toBe(true);
    expect(sentWorthSaying({ ...typed, uncertain: true })).toBe(true);
    expect(sentWorthSaying({ ...typed, toBot: true })).toBe(true);
  });
});

describe('snoozedFrom', () => {
  const flush = () => new Promise((r) => setTimeout(r, 0));
  const later = () => Date.now() + 60_000;

  it('hears the snooze Pick a time… asked the main window for, and no other', async () => {
    const heard = vi.fn();
    snoozedFrom(['claude:claude:a'], false, heard);
    // Your review of a PR of that key, another session, waking it, or a time from a menu of the
    // window's own (the dialog put away), isn't it.
    await snoozeReviewsAhead(['claude:claude:a'], later(), true);
    await snoozeAhead(['claude:claude:b'], later(), true);
    await snoozeAhead(['claude:claude:a'], null, true);
    await snoozeAhead(['claude:claude:a'], later());
    await flush();
    expect(heard).not.toHaveBeenCalled();
    // As the snooze is put, before anything draws it: a queue goes on only from what it listed.
    void snoozeAhead(['claude:claude:a'], later(), true);
    expect(heard).toHaveBeenCalledTimes(1);
    await flush();
    expect(heard).toHaveBeenCalledTimes(1);
  });

  it('waits on the last asked for alone', async () => {
    const first = vi.fn();
    const second = vi.fn();
    snoozedFrom(['claude:claude:c'], false, first);
    snoozedFrom(['claude:claude:c'], false, second);
    await snoozeAhead(['claude:claude:c'], later(), true);
    await flush();
    expect([first.mock.calls.length, second.mock.calls.length]).toEqual([0, 1]);
  });

  it('gives up on one that is never snoozed', async () => {
    vi.useFakeTimers();
    try {
      const heard = vi.fn();
      snoozedFrom(['northwind/app#12'], true, heard, 1000);
      vi.advanceTimersByTime(1500);
      await snoozeReviewsAhead(['northwind/app#12'], Date.now() + 60_000, true);
      await vi.runAllTimersAsync();
      expect(heard).not.toHaveBeenCalled();
    } finally {
      vi.useRealTimers();
    }
  });
});
