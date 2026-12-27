import { describe, expect, it } from 'vitest';
import { byRaise } from './lanes';
import { loudWords, movedWords, outOfLine, pageAnswered, pagedLabel, pagedMidturn, pagedWords, takenUp, urgentWords, withLoud, withUrgent } from './raised';
import type { Raised } from './types';

const NOW = 1_790_200_000_000;
const MIN = 60_000;
const yours = (at: number): Raised => ({ at });
const agents = (at: number): Raised => ({ at, agent: true });
const paged = (at: number, more: Partial<Raised> = {}): Raised => ({ at, kind: 'paged', agent: true, ...more });
const urgent = (at: number, more: Partial<Raised> = {}): Raised => ({ at, kind: 'urgent', agent: true, ...more });
const loud = (at: number, more: Partial<Raised> = {}): Raised => ({ at, kind: 'loud', ...more });

describe('byRaise', () => {
  it('has one order: yours, what paged you, urgent work, Loud ones, an agent’s, then the rest', () => {
    const list: [string, Raised | undefined][] = [
      ['rest', undefined],
      ['agent old', agents(1)],
      ['agent', agents(9)],
      ['loud', loud(7)],
      ['urgent', urgent(8)],
      ['paged old', paged(2)],
      ['paged', paged(3)],
      ['yours old', yours(1)],
      ['yours', yours(2)],
    ];
    expect([...list].sort((a, b) => byRaise(a[1], b[1])).map(([k]) => k)).toEqual(['yours', 'yours old', 'paged', 'paged old', 'urgent', 'loud', 'agent', 'agent old', 'rest']);
    // Urgent work is as urgent whenever it was said: what waited longest goes first.
    expect(byRaise(urgent(1), urgent(9))).toBe(0);
    expect(byRaise(loud(1), loud(9))).toBe(0);
  });
});

describe('what has a session ahead', () => {
  it('goes as you take it up, but for its work being urgent', () => {
    const u = urgent(1);
    expect(takenUp({ raised: paged(2), paged: paged(2), urgent: u })).toEqual({ raised: u, paged: undefined });
    expect(takenUp({ raised: yours(2) }).raised).toBeUndefined();
    expect([outOfLine({ raised: yours(1) }), outOfLine({ raised: paged(1) }), outOfLine({ raised: u, urgent: u }), outOfLine({})]).toEqual([true, true, false, false]);
  });

  it('takes urgent work’s place among the others', () => {
    const u: Raised = { at: 5, kind: 'urgent' };
    expect(withUrgent({}, u)).toEqual({ raised: u, urgent: u });
    expect(withUrgent({ raised: agents(1) }, u).raised).toEqual(u);
    expect(withUrgent({ raised: yours(1) }, u).raised).toEqual(yours(1));
    expect(withUrgent({ raised: paged(1), paged: paged(1) }, u).raised).toEqual(paged(1));
    // Cleared, a move or a page stands.
    expect(withUrgent({ raised: u, urgent: u }, undefined)).toEqual({ raised: undefined, urgent: undefined });
    expect(withUrgent({ raised: yours(1), urgent: u }, undefined).raised).toEqual(yours(1));
  });

  it('is Loud under all of them but an agent’s move, and quiet no more', () => {
    const [l, u] = [loud(5), urgent(1)];
    expect(withLoud({}, l)).toEqual({ raised: l, loud: l, quiet: false });
    expect(withLoud({ raised: agents(1) }, l).raised).toEqual(l);
    expect(withLoud({ raised: yours(1) }, l).raised).toEqual(yours(1));
    expect(withLoud({ raised: u, urgent: u }, l).raised).toEqual(u);
    expect(withLoud({ raised: l, loud: l }, undefined)).toEqual({ raised: undefined, loud: undefined });
    // What ends before it leaves it leading.
    expect(withUrgent({ raised: u, urgent: u, loud: l }, undefined).raised).toEqual(l);
    expect(takenUp({ raised: yours(1), loud: l }).raised).toEqual(l);
    expect(pageAnswered({ raised: paged(1), paged: paged(1), loud: l }).raised).toEqual(l);
    expect(outOfLine({ raised: l, loud: l })).toBe(false);
  });

  it('asks for you mid-turn only by a page', () => {
    expect(pagedMidturn({ status: 'working', paged: paged(1) })).toBe(true);
    expect(pagedMidturn({ status: 'unread', paged: paged(1) })).toBe(false);
    expect(pagedMidturn({ status: 'working' })).toBe(false);
  });
});

describe('its words', () => {
  it('say when and why it paged you, and whether your phone rang', () => {
    const said = pagedWords(paged(NOW - 3 * MIN, { went: 'sent', note: 'Search is down.' }), NOW);
    expect(said).toMatch(/^Paged you 3m ago: Search is down\. It’s at the top until/);
    expect(pagedLabel(paged(1))).toBe('Paged you');
    // Held back, or not known to have gone: it's tried, so a silent phone is no surprise.
    expect(pagedLabel(paged(1, { went: 'held' }))).toBe('Tried to page you');
    expect(pagedWords(paged(NOW, { went: 'held' }), NOW)).toContain('another page had gone out');
    expect(pagedWords(paged(NOW, { went: 'unsure' }), NOW)).toContain('may not have rung');
  });

  it('name no paging service, which is a setting', () => {
    for (const went of ['sent', 'held', 'unsure'] as const) expect(pagedWords(paged(NOW, { went }), NOW)).not.toMatch(/bark|pushover/i);
  });

  it('say whose word it is that work is urgent, and why', () => {
    expect(urgentWords(urgent(1, { note: 'Customers can’t pay' }))).toMatch(/^Urgent, its agent says: Customers can’t pay\./);
    expect(urgentWords({ at: 1, kind: 'urgent' })).toMatch(/^Urgent, you said\./);
    expect(urgentWords(urgent(1, { by: 'claude:c:1', byTitle: 'Fix checkout' }))).toContain('the work it helps with in “Fix checkout”');
  });

  it('say what Loud does, and whose it is on a helper', () => {
    expect(loudWords(loud(1))).toMatch(/^Loud: it goes ahead of the rest each time it waits on you/);
    expect(loudWords(loud(1, { by: 'claude:c:1', byTitle: 'Offline maps' }))).toBe('Goes ahead with the session it helps, “Offline maps”, which is Loud');
  });

  it('say who moved one up', () => {
    expect(movedWords({ at: 1, agent: true, byTitle: 'Orchestrator', note: 'The deploy waits on it' })).toMatch(/^Moved to the top by Orchestrator: The deploy waits on it\./);
  });
});
