import { describe, expect, it } from 'vitest';
import { placeHelpers } from '../boardLists';
import * as fx from '../testing/fixtures';
import type { Session } from '../types';
import { helpersUnder, SESSION_GROUPS, SESSION_SORTS, sessionSections, sortSessions, waitingQueue, type SessionItem, type SessionSection } from './SessionsView';

const item = (key: string, lastActivity: number, status: Session['status'] = 'idle', lastPromptAt = lastActivity, statusSince: number | null = null, startedAt: number | null = null): SessionItem => ({
  kind: 'agent',
  key: `lane::${key}`,
  lane: fx.lane(),
  session: fx.session({ key, lastActivity, status, lastPromptAt, statusSince, startedAt }),
});

const keys = (rows: SessionItem[]) => rows.map((r) => r.session.key);

describe('sessions by CPU', () => {
  const rows = [item('busy', 5, 'working', 5, 5), item('blocked', 4, 'needs', 4, 4), item('quiet', 3, 'working', 3, 3), item('hungry', 2, 'working', 2, 9), item('resting', 1)];
  const cores = new Map([['busy', 0.4], ['hungry', 2.1], ['resting', 0.1]]);
  const by = (flat: boolean, rs = rows, used: ReadonlyMap<string, number> = cores) => sessionSections(rs, 'cpu', 'apart', undefined, flat, false, used).map((s) => keys(s.rows));

  it('puts the one that uses the most first under each heading, or in all of them', () => {
    expect(by(false)).toEqual([['blocked'], ['hungry', 'busy', 'quiet'], ['resting']]);
    expect(by(true)).toEqual([['hungry', 'busy', 'resting', 'blocked', 'quiet']]);
  });

  it('is as it is by status until what they use is known', () => {
    expect(by(false, rows, new Map())).toEqual(sessionSections(rows, 'status').map((s) => keys(s.rows)));
  });

  it('counts what’s listed under a session, which goes with it', () => {
    const helper = item('helper', 6, 'working', 6, 6);
    helper.session.helper = { parent: 'quiet' } as Session['helper'];
    expect(by(false, [...rows, helper], new Map([...cores, ['helper', 3]]))[1]).toEqual(['quiet', 'helper', 'hungry', 'busy']);
  });
});

describe('sortSessions by status', () => {
  it('orders the rest newest first by last prompt', () => {
    const at = (d: number, h: number) => new Date(2026, 8, d, h, 0).getTime();
    const rows = [item('old', at(10, 9)), item('today2', at(24, 14)), item('yday', at(23, 23)), item('today1', at(24, 1)), item('week', at(19, 12))];
    expect(keys(sortSessions(rows, 'status'))).toEqual(['today2', 'today1', 'yday', 'week', 'old']);
  });

  it('orders idle sessions by last prompt, falling back to last activity', () => {
    const at = (d: number, h: number) => new Date(2026, 8, d, h, 0).getTime();
    const rows = [
      item('older-prompt', at(24, 9), 'idle', at(20, 9)),
      item('same-prompt-older-act', at(23, 20), 'idle', at(23, 20)),
      item('same-prompt-newer-act', at(24, 10), 'idle', at(23, 20)),
    ];
    expect(keys(sortSessions(rows, 'status'))).toEqual(['same-prompt-newer-act', 'same-prompt-older-act', 'older-prompt']);
  });

  it("puts what needs you, your turns and working agents first, in the bar's order", () => {
    const at = (d: number, h: number) => new Date(2026, 8, d, h, 0).getTime();
    const rows = [
      item('idle', at(24, 14)),
      item('busy-old', at(24, 14), 'working', at(24, 9), at(24, 9)),
      item('busy-new', at(24, 12), 'working', at(24, 11), at(24, 11)),
      item('turn', at(20, 10), 'unread'),
      item('blocked', at(24, 12), 'needs', at(24, 11), at(24, 12)),
      item('failed', at(23, 8), 'error', at(23, 8), at(23, 8)),
      item('stopped', at(23, 9), 'stopped'),
    ];
    // Each the longest first.
    expect(keys(sortSessions(rows, 'status'))).toEqual(['failed', 'blocked', 'turn', 'busy-old', 'busy-new', 'idle', 'stopped']);
    // With `[queue] newest_first`, what waits on you is the latest first, as the queue goes; the
    // rest stay as they are, and so does the list sorted by start.
    const latest = (sort: 'status' | 'started') => keys(sessionSections(rows, sort, 'apart', undefined, false, true).flatMap((s) => s.rows));
    expect(latest('status')).toEqual(['blocked', 'failed', 'turn', 'busy-old', 'busy-new', 'idle', 'stopped']);
    expect(latest('started')).toEqual(keys(sortSessions(rows, 'started')));
  });

  it('goes by the helper the queue goes to first, the latest first', () => {
    const at = (h: number) => new Date(2026, 8, 24, h, 0).getTime();
    const asks = (key: string, since: number): SessionItem => {
      const r = item(key, since, 'needs', since, since);
      return { ...r, session: { ...r.session, helper: { parent: 'boss', pr: null, report: true, yours: false } } };
    };
    const rows = placeHelpers([item('boss', at(8)), asks('first', at(9)), asks('last', at(13)), item('blocked', at(11), 'needs', at(11), at(11))], false);
    const heads = (latestFirst: boolean) => sessionSections(rows, 'status', 'apart', undefined, false, latestFirst)[0].rows.filter((r) => !r.nested).map((r) => r.session.key);
    expect(heads(false)).toEqual(['boss', 'blocked']);
    // By the one that asked last, not the first, which would put it after the other.
    expect(heads(true)).toEqual(['boss', 'blocked']);
  });

  it('keeps snoozed sessions after Idle, the soonest back first, unless they run', () => {
    const at = (d: number, h: number) => new Date(2026, 8, d, h, 0).getTime();
    const snoozed = (r: SessionItem, until: number): SessionItem => ({ ...r, session: { ...r.session, snoozedUntil: until } });
    const rows = [
      item('blocked', at(24, 12), 'needs', at(24, 11), at(24, 12)),
      snoozed(item('later', at(24, 12), 'needs', at(24, 11), at(24, 12)), at(24, 18)),
      snoozed(item('soon', at(24, 13), 'unread'), at(24, 16)),
      snoozed(item('quiet', at(20, 9)), at(24, 17)),
      snoozed(item('busy', at(24, 14), 'working', at(24, 14), at(24, 14)), at(24, 16)),
      item('idle', at(24, 14)),
    ];
    expect(keys(sortSessions(rows, 'status'))).toEqual(['blocked', 'busy', 'idle', 'soon', 'quiet', 'later']);
  });

  it('lists one set aside for its side conversation with what works, out of Needs you', () => {
    const at = (d: number, h: number) => new Date(2026, 8, d, h, 0).getTime();
    const aside = item('aside', at(24, 12), 'needs', at(24, 11), at(24, 10));
    const rows = [item('blocked', at(24, 12), 'needs', at(24, 11), at(24, 12)), { ...aside, session: { ...aside.session, aside: at(24, 14) } }, item('busy', at(24, 14), 'working', at(24, 14), at(24, 14)), item('idle', at(24, 14))];
    const sections = sessionSections(rows, 'status');
    expect(sections.slice(0, 2).map((s) => [s.label, keys(s.rows)])).toEqual([
      ['Needs you', ['blocked']],
      ['Working', ['aside', 'busy']],
    ]);
  });

  it('lists a turn waiting for Jev’s read of its reply with what works, out of Your turn', () => {
    const at = (d: number, h: number) => new Date(2026, 8, d, h, 0).getTime();
    const ended = item('ended', at(24, 14), 'unread', at(24, 14), at(24, 14));
    const rows = [item('done', at(24, 12), 'unread', at(24, 11), at(24, 12)), { ...ended, session: { ...ended.session, reading: at(24, 14) } }, item('busy', at(24, 14), 'working', at(24, 14), at(24, 14))];
    expect(sessionSections(rows, 'status').map((s) => [s.label, keys(s.rows)])).toEqual([
      ['Your turn', ['done']],
      ['Working', ['busy', 'ended']],
    ]);
    // Marked seen ahead of the engine, it's idle, wherever the read is.
    const seen = { ...ended, session: { ...ended.session, status: 'idle' as const, reading: at(24, 14) } };
    expect(sessionSections([seen], 'status').map((s) => [s.label, keys(s.rows)])).toEqual([['Idle', ['ended']]]);
  });

  it('keeps an idle parent waiting on reporting helpers in Working with its helpers nested under it', () => {
    const at = (d: number, h: number) => new Date(2026, 8, d, h, 0).getTime();
    const boss = item('boss', at(24, 14), 'idle', at(24, 13), at(24, 14));
    const coord: SessionItem = { ...boss, session: { ...boss.session, waitingHelpers: { working: 1, waiting: 0, since: at(24, 13) } } };
    const midBase = item('mid', at(24, 13), 'idle', at(24, 13), at(24, 13));
    const mid: SessionItem = { ...midBase, session: { ...midBase.session, helper: { parent: 'boss', pr: null, report: true, yours: false }, waitingHelpers: { working: 1, waiting: 0, since: at(24, 13) } } };
    const leafBase = item('leaf', at(24, 13), 'working', at(24, 13), at(24, 13));
    const leaf: SessionItem = { ...leafBase, session: { ...leafBase.session, helper: { parent: 'mid', pr: null, report: true, yours: false } } };
    const busy = item('busy', at(24, 14), 'working', at(24, 14), at(24, 14));
    const idle = item('plain', at(24, 14), 'idle', at(24, 14), at(24, 14));
    const placed = placeHelpers([coord, mid, leaf, busy, idle], false);
    expect(sessionSections(placed, 'status').map((s) => [s.label, keys(s.rows)])).toEqual([
      ['Working', ['boss', 'mid', 'leaf', 'busy']],
      ['Idle', ['plain']],
    ]);
  });
});

describe('sortSessions by start', () => {
  it('lists the newest start first under each heading, and with no groups whatever the status, snoozed ones in place too', () => {
    const at = (d: number, h: number) => new Date(2026, 8, d, h, 0).getTime();
    const late = item('snoozed', at(24, 12), 'unread', at(24, 12), null, at(23, 12));
    const rows = [
      item('old-busy', at(24, 14), 'working', at(24, 14), at(24, 14), at(20, 9)),
      item('new-idle', at(24, 13), 'idle', at(24, 13), null, at(24, 13)),
      item('blocked', at(24, 12), 'needs', at(24, 11), at(24, 12), at(22, 9)),
      { ...late, session: { ...late.session, snoozedUntil: at(24, 18) } },
    ];
    expect(keys(sortSessions(rows, 'started'))).toEqual(['blocked', 'old-busy', 'new-idle', 'snoozed']);
    expect(keys(sessionSections(rows, 'started', 'apart', undefined, true).flatMap((s) => s.rows))).toEqual(['new-idle', 'snoozed', 'blocked', 'old-busy']);
  });

  it("goes by the last prompt where a session's start isn't known", () => {
    const at = (d: number, h: number) => new Date(2026, 8, d, h, 0).getTime();
    const rows = [item('known', at(24, 14), 'idle', at(24, 14), null, at(22, 9)), item('unknown', at(24, 10), 'idle', at(23, 9))];
    expect(keys(sortSessions(rows, 'started'))).toEqual(['unknown', 'known']);
  });
});

describe('sessionSections', () => {
  const at = (d: number, h: number) => new Date(2026, 8, d, h, 0).getTime();
  const heads = (sections: SessionSection[]) => sections.map((s) => `${s.label} ${keys(s.rows).join(',')}`);

  // Snoozed came before Idle until it was asked below it (2026-12-23).
  it('heads the status order as the other views do, Snoozed last, leaving out headings with nothing under them', () => {
    const later = item('later', at(24, 12), 'needs', at(24, 11), at(24, 12));
    const rows = [
      item('old', at(10, 9)),
      item('busy', at(24, 14), 'working', at(24, 14), at(24, 14)),
      item('blocked', at(24, 12), 'needs', at(24, 11), at(24, 12)),
      { ...later, session: { ...later.session, snoozedUntil: at(24, 18) } },
      item('today', at(24, 14)),
    ];
    const sections = sessionSections(rows, 'status');
    expect(heads(sections)).toEqual(['Needs you blocked', 'Working busy', 'Idle today,old', 'Snoozed later']);
    // What wants you, runs or is idle heads as a bay does; Snoozed as a section.
    expect(sections.map((s) => s.bay ?? s.id)).toEqual(['needs', 'working', 'idle', 'snoozed']);
    expect(keys(sortSessions(rows, 'status'))).toEqual(sections.flatMap((s) => keys(s.rows)));
  });

  // From the review of #1118: Sort's tooltip kept Snoozed before Idle once the headings had it last.
  it('is said in the headings’ order by the tooltips of Sort and Group', () => {
    const inOrder = (title: string | undefined, words: string[]) => {
      const at = words.map((w) => (title ?? '').toLowerCase().indexOf(w));
      expect(at.every((i, n) => i >= 0 && (n === 0 || i > at[n - 1])), title).toBe(true);
    };
    inOrder(SESSION_SORTS.find((o) => o.id === 'status')?.title, ['needs you', 'your turn', 'working', 'idle', 'snoozed']);
    inOrder(SESSION_GROUPS[0].title, ['needs you', 'your turn', 'working', 'idle', 'snoozed']);
  });

  // Sort orders the rows and Group heads them (asked 2026-12-21): by start, under the status
  // headings, no day's.
  it('keeps the status headings by start, each the newest first', () => {
    const rows = [
      item('old-busy', at(24, 14), 'working', at(24, 14), at(24, 14), at(20, 9)),
      item('new-idle', at(24, 13), 'idle', at(24, 13), null, at(24, 13)),
      item('yday', at(24, 12), 'needs', at(24, 11), at(24, 12), at(23, 9)),
      item('long-ago', at(24, 10), 'idle', at(24, 10), null, at(2, 9)),
    ];
    expect(heads(sessionSections(rows, 'started'))).toEqual(['Needs you yday', 'Working old-busy', 'Idle new-idle,long-ago']);
  });

  it('with no groups, lists them under no heading: by status in the headings’ order, by start the newest first', () => {
    const rows = [
      item('old-busy', at(24, 14), 'working', at(24, 14), at(24, 14), at(20, 9)),
      item('new-idle', at(24, 13), 'idle', at(24, 13), null, at(24, 13)),
      item('yday', at(24, 12), 'needs', at(24, 11), at(24, 12), at(23, 9)),
      item('long-ago', at(24, 10), 'idle', at(24, 10), null, at(2, 9)),
    ];
    const flat = (sort: 'status' | 'started') => sessionSections(rows, sort, 'apart', undefined, true).map((s) => [s.id, s.label, keys(s.rows)]);
    expect(flat('status')).toEqual([['all', '', ['yday', 'old-busy', 'new-idle', 'long-ago']]]);
    expect(flat('started')).toEqual([['all', '', ['new-idle', 'yday', 'old-busy', 'long-ago']]]);
    expect(sessionSections([], 'status', 'apart', undefined, true)).toEqual([]);
  });
});

describe('helpers in Sessions', () => {
  const at = (h: number) => new Date(2026, 8, 24, h, 0).getTime();
  const helper = (r: SessionItem, parent: string): SessionItem => ({ ...r, session: { ...r.session, helper: { parent } } });
  const rows = (s: SessionSection[]) => s.flatMap((x) => x.rows.map((r) => `${x.id} ${'  '.repeat(r.nested ? (r.depth ?? 1) : 0)}${r.session.key}`));

  it('lists each helper under the session it works for, in the headings’ order, where that session goes', () => {
    const list = [
      item('boss', at(13), 'idle', at(13)),
      helper(item('slow', at(14), 'working', at(10), at(10)), 'boss'),
      helper(item('quick', at(14), 'working', at(12), at(12)), 'boss'),
      item('other', at(12), 'working', at(11), at(11)),
    ];
    // The longest at work first, as Working lists them.
    expect(rows(sessionSections(list, 'status'))).toEqual(['working other', 'idle boss', 'idle   slow', 'idle   quick']);
    // By start too, under the session's heading.
    expect(rows(sessionSections(list, 'started')).filter((r) => r.includes('boss') || r.includes('  '))).toEqual(['idle boss', 'idle   slow', 'idle   quick']);
  });

  it('takes the session into Needs you with a helper that waits on you, by the helper’s wait', () => {
    const list = [item('blocked', at(12), 'needs', at(11), at(12)), item('boss', at(13), 'idle', at(13)), helper(item('asks', at(14), 'needs', at(10), at(11)), 'boss')];
    expect(rows(sessionSections(list, 'status'))).toEqual(['needs boss', 'needs   asks', 'needs blocked']);
    // One that waits on you itself goes by its own wait.
    const waiting = [item('boss', at(13), 'needs', at(12), at(13)), helper(item('asks', at(14), 'needs', at(10), at(10)), 'boss'), item('blocked', at(12), 'needs', at(11), at(12))];
    expect(rows(sessionSections(waiting, 'status'))).toEqual(['needs blocked', 'needs boss', 'needs   asks']);
  });

  it('lists a helper whose session isn’t listed, and a helper’s helper under the helper', () => {
    const list = [helper(item('alone', at(14), 'needs', at(10), at(11)), 'gone'), item('boss', at(13), 'idle', at(13)), helper(item('kid', at(14), 'working', at(12), at(12)), 'boss'), helper(item('grandkid', at(14), 'needs', at(12), at(12)), 'kid')];
    // The session goes up to Needs you by what waits on you however deep it is.
    expect(rows(sessionSections(list, 'status'))).toEqual(['needs alone', 'needs boss', 'needs   kid', 'needs     grandkid']);
  });

  it('lists the ones under each session in the headings’ order, each followed by its own', () => {
    const list = [
      item('boss', at(9), 'idle', at(9)),
      helper(item('calm', at(14), 'working', at(13), at(13)), 'boss'),
      helper(item('long', at(14), 'working', at(10), at(10)), 'boss'),
      helper(item('deep', at(14), 'working', at(12), at(12)), 'long'),
      helper(item('deeper', at(14), 'working', at(11), at(11)), 'long'),
    ];
    expect(rows(sessionSections(list, 'status'))).toEqual(['idle boss', 'idle   long', 'idle     deeper', 'idle     deep', 'idle   calm']);
    // Pinned, the same under it.
    const under = helpersUnder(list, new Set(['boss'])).get('boss') ?? [];
    expect(under.map((r) => `${r.depth} ${r.session.key}`)).toEqual(['1 long', '2 deeper', '2 deep', '1 calm']);
  });

  it('says which helpers work in another worktree than their session’s, which their rows name', () => {
    const elsewhere = helper(item('there', at(14), 'working', at(12), at(12)), 'boss');
    const list = [item('boss', at(13), 'idle', at(13)), helper(item('here', at(14), 'working', at(11), at(11)), 'boss'), { ...elsewhere, lane: fx.lane({ id: 'other' }) }];
    const under = sessionSections(list, 'status').flatMap((s) => s.rows).filter((r) => r.nested);
    expect(under.map((r) => `${r.session.key} ${r.elsewhere ? 'elsewhere' : 'here'}`)).toEqual(['here here', 'there elsewhere']);
    // Against the session it's right under: one under that helper, in its worktree, needn't say it.
    const deep = { ...helper(item('deep', at(14), 'working', at(13), at(13)), 'there'), lane: fx.lane({ id: 'other' }) };
    const nested = sessionSections([...list, deep], 'status').flatMap((s) => s.rows).filter((r) => r.nested);
    expect(nested.map((r) => `${r.session.key} ${r.elsewhere ? 'elsewhere' : 'here'}`)).toEqual(['here here', 'there elsewhere', 'deep here']);
  });
});

describe('sessions another one started, in Sessions', () => {
  const at = (h: number) => new Date(2026, 8, 24, h, 0).getTime();
  const from = (r: SessionItem, key: string, how: 'started' | 'fork' = 'started'): SessionItem => ({ ...r, session: { ...r.session, origin: { key, how } } });
  const helper = (r: SessionItem, parent: string): SessionItem => ({ ...r, session: { ...r.session, helper: { parent } } });
  const rows = (s: SessionSection[]) => s.flatMap((x) => x.rows.map((r) => `${x.id} ${'  '.repeat(r.nested ? (r.depth ?? 1) : 0)}${r.session.key}`));

  it('lists one under the session that started it only when asked to, and a fork on its own', () => {
    const list = [item('boss', at(13), 'idle', at(13)), from(item('kid', at(12), 'idle', at(12)), 'boss'), from(item('copy', at(11), 'idle', at(11)), 'boss', 'fork')];
    expect(rows(sessionSections(list, 'status'))).toEqual(['idle boss', 'idle kid', 'idle copy']);
    expect(rows(sessionSections(list, 'status', 'under'))).toEqual(['idle boss', 'idle   kid', 'idle copy']);
    expect(rows(sessionSections(list, 'started', 'under'))).toEqual(['idle boss', 'idle   kid', 'idle copy']);
  });

  it('takes its session as far up as it is itself, where a helper at work wouldn’t', () => {
    const boss = item('boss', at(10), 'idle', at(10));
    const other = item('other', at(13), 'working', at(11), at(11));
    const working = from(item('kid', at(14), 'working', at(12), at(12)), 'boss');
    expect(rows(sessionSections([boss, working, other], 'status', 'under'))).toEqual(['working other', 'working boss', 'working   kid']);
    const turn = from(item('kid', at(14), 'unread', at(12), at(14)), 'boss');
    expect(rows(sessionSections([boss, turn, other], 'status', 'under'))).toEqual(['unread boss', 'unread   kid', 'working other']);
    const asks = from(item('kid', at(14), 'needs', at(12), at(14)), 'boss');
    expect(rows(sessionSections([boss, asks, other], 'status', 'under'))).toEqual(['needs boss', 'needs   kid', 'working other']);
    // A helper of it at work stays with its session, as it does under a session of yours.
    const check = helper(item('check', at(14), 'working', at(12), at(12)), 'kid');
    const idleKid = from(item('kid', at(11), 'idle', at(11)), 'boss');
    expect(rows(sessionSections([boss, idleKid, check, other], 'status', 'under'))).toEqual(['working other', 'idle boss', 'idle   kid', 'idle     check']);
  });

  it('lists the ones under a session as its headings list sessions: Needs you, Your turn, Working, Idle, Snoozed', () => {
    const boss = item('boss', at(8), 'idle', at(8));
    const kid = (key: string, status: Session['status'], since: number, over: Partial<Session> = {}) => {
      const r = item(key, at(since), status, at(since), at(since));
      return from({ ...r, session: { ...r.session, ...over } }, 'boss');
    };
    const list = [
      boss,
      kid('done', 'idle', 9),
      kid('late', 'working', 12),
      kid('dozing', 'unread', 10, { snoozedUntil: at(18) }),
      kid('turn', 'unread', 13),
      kid('busy', 'working', 9),
      kid('asks', 'needs', 14),
      // Back sooner though its turn ended later: snoozed ones go by when they're back.
      kid('napping', 'unread', 12, { snoozedUntil: at(16) }),
    ];
    const order = ['asks', 'turn', 'busy', 'late', 'done', 'napping', 'dozing'];
    expect(rows(sessionSections(list, 'status', 'under'))).toEqual(['needs boss', ...order.map((k) => `needs   ${k}`)]);
    // By start, and under a pinned session, the same.
    expect(rows(sessionSections(list, 'started', 'under')).filter((r) => r.includes('  ')).map((r) => r.split(' ').pop())).toEqual(order);
    expect(keys(helpersUnder(list, new Set(['boss']), 'under').get('boss') ?? [])).toEqual(order);
  });

  it('nests every one of a long chain as deep as it goes, under the session at its top', () => {
    const chain = ['s0', 's1', 's2', 's3', 's4', 's5'].map((k, i) => (i === 0 ? item(k, at(9), 'idle', at(9)) : from(item(k, at(9 + i), 'idle', at(9 + i)), `s${i - 1}`)));
    const last = chain.length - 1;
    chain[last] = { ...chain[last], session: { ...chain[last].session, status: 'needs', statusSince: at(14) } };
    expect(rows(sessionSections(chain, 'status', 'under'))).toEqual(['needs s0', 'needs   s1', 'needs     s2', 'needs       s3', 'needs         s4', 'needs           s5']);
    expect((helpersUnder(chain, new Set(['s0']), 'under').get('s0') ?? []).map((r) => `${r.depth} ${r.session.key}`)).toEqual(['1 s1', '2 s2', '3 s3', '4 s4', '5 s5']);
  });

  it('takes a snoozed session up with what under it is further up, and leaves it snoozed otherwise', () => {
    const snoozed = (r: SessionItem): SessionItem => ({ ...r, session: { ...r.session, snoozedUntil: at(18) } });
    const boss = snoozed(item('boss', at(10), 'needs', at(9), at(10)));
    expect(rows(sessionSections([boss, from(item('kid', at(14), 'working', at(12), at(12)), 'boss')], 'status', 'under'))).toEqual(['working boss', 'working   kid']);
    expect(rows(sessionSections([boss, helper(item('asks', at(14), 'needs', at(12), at(12)), 'boss')], 'status'))).toEqual(['needs boss', 'needs   asks']);
    expect(rows(sessionSections([boss, from(item('kid', at(14), 'idle', at(12)), 'boss')], 'status', 'under'))).toEqual(['snoozed boss', 'snoozed   kid']);
  });

  it('lists one on its own when its session isn’t listed, and sessions that name each other both', () => {
    expect(rows(sessionSections([from(item('kid', at(12), 'idle', at(12)), 'gone')], 'status', 'under'))).toEqual(['idle kid']);
    const loop = [from(item('a', at(13), 'idle', at(13)), 'b'), from(item('b', at(12), 'idle', at(12)), 'a')];
    expect(rows(sessionSections(loop, 'status', 'under'))).toEqual(['idle a', 'idle b']);
  });

  it('lists the sessions a pinned session started under it, with their helpers, when asked to', () => {
    const list = [item('boss', at(13), 'idle', at(13)), from(item('kid', at(12), 'idle', at(12)), 'boss'), helper(item('check', at(14), 'working', at(11), at(11)), 'kid')];
    expect((helpersUnder(list, new Set(['boss']), 'under').get('boss') ?? []).map((r) => `${r.depth} ${r.session.key}`)).toEqual(['1 kid', '2 check']);
    expect(helpersUnder(list, new Set(['boss'])).has('boss')).toBe(false);
  });
});

describe('waitingQueue', () => {
  it('lists what waits on you in the status order, pinned ones too, and leaves snoozed ones to wait', () => {
    const at = (d: number, h: number) => new Date(2026, 8, d, h, 0).getTime();
    const rows = [
      item('idle', at(24, 14)),
      item('busy', at(24, 12), 'working', at(24, 11), at(24, 11)),
      item('turn-old', at(24, 9), 'unread', at(24, 9), at(24, 9)),
      item('turn-new', at(24, 13), 'unread', at(24, 13), at(24, 13)),
      item('blocked', at(24, 12), 'needs', at(24, 11), at(24, 12)),
      item('failed', at(23, 8), 'error', at(23, 8), at(23, 8)),
    ];
    const later = item('later', at(24, 12), 'needs', at(24, 11), at(24, 10));
    rows.push({ ...later, session: { ...later.session, snoozedUntil: at(24, 18) } });
    expect(waitingQueue(rows).map((r) => r.session.key)).toEqual(['failed', 'blocked', 'turn-old', 'turn-new']);
    // Nothing can be done to one on a Mac that's away, which the bar and the notch leave out too.
    const on = (r: SessionItem, online: boolean): SessionItem => ({ ...r, lane: { ...r.lane, device: { short: 'mini', name: 'Mac mini', color: 'teal', online, lastSeen: null } } });
    expect(waitingQueue(rows.map((r) => (r.session.key === 'blocked' ? on(r, false) : r.session.key === 'turn-old' ? on(r, true) : r))).map((r) => r.session.key)).toEqual(['failed', 'turn-old', 'turn-new']);
  });
});

// A row under Working keeps its place while it stays there (asked 2026-12-21: rows jumped about
// under Working): when its status began moves under it as its helpers start and report, as it
// goes from waiting on them to working itself, or as a turn starts on the heels of the last.
describe('sessionSections holding Working in place', () => {
  const H = 3_600_000;
  const working = (key: string, since: number, over: Partial<Session> = {}): SessionItem => ({ ...item(key, since, 'working', since, since), session: fx.session({ key, status: 'working', statusSince: since, lastActivity: since, lastPromptAt: since, ...over }) });
  const list = (rows: SessionItem[], was: ReadonlyMap<string, number>) => {
    const next = new Map<string, number>();
    const sections = sessionSections(rows, 'status', 'apart', { was, next });
    return { order: sections.flatMap((s) => [s.id, ...keys(s.rows)]), next };
  };

  it('keeps a row’s place while the time its helpers’ wait began moves, and as it goes back to work itself', () => {
    const first = list([working('a', 1 * H), working('b', 2 * H, { status: 'idle', waitingHelpers: { working: 1, waiting: 0, since: 2 * H } }), working('c', 3 * H)], new Map());
    expect(first.order).toEqual(['working', 'a', 'b', 'c']);
    // A helper of b's reports and another starts: its wait began later, and it's still under Working.
    const rows = [working('a', 1 * H), working('b', 2 * H, { status: 'idle', waitingHelpers: { working: 1, waiting: 0, since: 4 * H } }), working('c', 3 * H)];
    expect(list(rows, first.next).order).toEqual(['working', 'a', 'b', 'c']);
    // Without what the list had, it goes by when its wait began, after c.
    expect(list(rows, new Map()).order).toEqual(['working', 'a', 'c', 'b']);
    // Its helpers done, it works on itself again, from later still.
    expect(list([working('a', 1 * H), working('b', 5 * H), working('c', 3 * H)], list(rows, first.next).next).order).toEqual(['working', 'a', 'b', 'c']);
  });

  it('keeps a row’s place through a turn that starts on the heels of the last, and moves one that left', () => {
    const first = list([working('a', 1 * H), working('b', 2 * H), working('c', 3 * H)], new Map());
    // a starts a new turn without the list seeing it end; b's turn ends.
    const second = list([working('a', 5 * H), { ...item('b', 4 * H, 'unread', 2 * H, 4 * H) }, working('c', 3 * H)], first.next);
    expect(second.order).toEqual(['unread', 'b', 'working', 'a', 'c']);
    // b back at work comes under Working anew, at the end.
    expect(list([working('a', 5 * H), working('b', 6 * H), working('c', 3 * H)], second.next).order).toEqual(['working', 'a', 'c', 'b']);
  });

  it('lists one back from Needs you, where its helper’s ask took it, by its own status’s start: it never stopped working', () => {
    const helper = (status: Session['status'], since: number): SessionItem => {
      const r = item('h', since, status, since, since);
      return { ...r, session: { ...r.session, helper: { parent: 'a', report: true } } };
    };
    const first = list([working('a', 1 * H), working('b', 2 * H), helper('working', 1 * H)], new Map());
    expect(first.order).toEqual(['working', 'a', 'h', 'b']);
    // Its helper asks for approval: a goes under Needs you, with it.
    const asked = list([working('a', 1 * H), working('b', 2 * H), helper('needs', 4 * H)], first.next);
    expect(asked.order).toEqual(['needs', 'a', 'h', 'working', 'b']);
    // Approved, a is back where it was, ahead of b, by when its own turn began.
    expect(list([working('a', 1 * H), working('b', 2 * H), helper('working', 5 * H)], asked.next).order).toEqual(['working', 'a', 'h', 'b']);
  });

  it('leaves Needs you and Your turn to their queues', () => {
    const asks = (key: string, since: number): SessionItem => item(key, since, 'needs', since, since);
    const first = list([asks('a', 1 * H), asks('b', 2 * H)], new Map());
    expect(list([asks('a', 3 * H), asks('b', 2 * H)], first.next).order).toEqual(['needs', 'b', 'a']);
    expect(first.next.size).toBe(0);
  });
});
