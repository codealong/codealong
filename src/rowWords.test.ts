import { describe, expect, it } from 'vitest';
import { rowWords } from './insights';
import { prStand, worstFirst } from './prStatus';
import * as fx from './testing/fixtures';
import type { Pr, Session } from './types';

const said = (over: Partial<Session>) => rowWords(fx.session(over)).map((w) => (w.pill ? `[${w.label}]` : w.label));
const insight = (over: object) => over as Session['insight'];

// A word stays on a one-line row only when it would change which row you open next (asked 2026-12-21).
describe('rowWords', () => {
  it('leaves out what the heading, the glyph or the reply says already', () => {
    expect(said({ status: 'needs', need: 'reply' })).toEqual([]);
    expect(said({ status: 'unread', insight: insight({ landing: 'landed' }) })).toEqual([]);
    expect(said({ status: 'unread', insight: insight({ landing: 'pushed', ending: 'offer' }) })).toEqual([]);
  });

  it('keeps a pill for what waits on you some other way, or went wrong', () => {
    expect(said({ status: 'needs', need: 'approval' })).toEqual(['[Needs approval]']);
    expect(said({ status: 'needs', need: 'approval', insight: insight({ risk: 3 }) })).toEqual(['[Needs approval]', '[Destructive]']);
    expect(said({ status: 'unread', insight: insight({ landing: 'blocked' }) })).toEqual(['[Blocked]']);
  });

  it('says first what has it ahead of the rest: moved up, then a page, then urgent work', () => {
    const [move, paged, urgent] = [{ at: 1 }, { at: 1, kind: 'paged' as const, agent: true }, { at: 1, kind: 'urgent' as const, agent: true }];
    expect(said({ status: 'needs', need: 'approval', raised: move, paged, urgent })).toEqual(['Top', '[Paged you]', '[Urgent]', '[Needs approval]']);
    const loud = { at: 1, kind: 'loud' as const };
    expect(said({ status: 'working', raised: urgent, urgent, loud })).toEqual(['[Urgent]', 'Loud']);
    // Ahead by the page alone, it wasn't moved to the top by anyone.
    expect(said({ status: 'working', raised: paged, paged })).toEqual(['[Paged you]']);
    expect(said({ status: 'working', raised: { ...paged, went: 'held' }, paged: { ...paged, went: 'held' } })).toEqual(['[Tried to page you]']);
  });

  it('says quietly what’s left to do, and that there’s nothing', () => {
    expect(said({ status: 'unread', insight: insight({ landing: 'landed', ending: 'handoff' }) })).toEqual(['Next step is yours']);
    expect(said({ status: 'unread', insight: insight({ landing: 'committed' }) })).toEqual(['Committed']);
    expect(said({ status: 'unread', finished: { sure: true, why: ['its PR merged'] } as Session['finished'] })).toEqual(['Finished']);
  });
});

describe('prStand', () => {
  const pr = (over: Partial<Pr>) => ({ state: 'open', merge: 'clean', checks: { passed: 1, failed: 0, pending: 0 }, updatedAt: 0, ...over }) as Pr;
  it('says what holds a PR up, and nothing while nothing does', () => {
    expect(prStand(pr({ state: 'approved', checks: { passed: 1, failed: 2, pending: 0 } as Pr['checks'] }))).toMatchObject({ icon: 'pr-failing', tone: 'alert', says: '2 checks fail' });
    expect(prStand(pr({ merge: 'conflicts' })).says).toBe('Conflicts');
    expect(prStand(pr({ state: 'approved' }))).toMatchObject({ icon: 'pr-approved', says: null });
    expect(prStand(pr({})).says).toBeNull();
  });
  it('leaves changes to their reviewer once asked to look again, and counts no approval of an earlier commit', () => {
    expect(prStand({ ...pr({ state: 'changes' }), turn: { kind: 'rereviewAsked', who: 'ana' } as never })).toMatchObject({ tone: 'plain', says: null });
    expect(prStand(pr({ state: 'approved', staleApproval: { by: ['ana'], commit: 'abc1234' } as Pr['staleApproval'] }))).toMatchObject({ icon: 'pr', tone: 'plain' });
  });
  it('puts the one that needs something first, and ended ones last', () => {
    const list = [pr({ state: 'merged' }), pr({ state: 'draft' }), pr({ state: 'approved' }), pr({ state: 'changes' })];
    expect(worstFirst(list).map((p) => p.state)).toEqual(['changes', 'approved', 'draft', 'merged']);
  });
});
