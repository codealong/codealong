import { describe, expect, it } from 'vitest';
import { askOf, forOpen, listedIn, newSessionAfter, newSessionDraft, showsStart, type NewSessionShown } from './newSession';
import * as fx from './testing/fixtures';

const shown = (over: string | null): NewSessionShown => ({
  ask: { laneId: 'l1' },
  kept: 'new',
  over,
  opened: 1,
  sending: null,
  error: null,
  started: null,
});

describe('New session', () => {
  it('stays over the row it opened over, and goes once another is picked', () => {
    const n = shown('l1::a');
    expect(newSessionAfter(n, 'l1::a')).toBe(n);
    expect(newSessionAfter(n, 'l1::b')).toBeNull();
    expect(newSessionAfter(n, null)).toBeNull();
    expect(newSessionAfter(null, 'l1::a')).toBeNull();
  });

  it('takes the row the window selects by itself when it opened over none', () => {
    const n = shown(null);
    expect(newSessionAfter(n, 'l1::top')).toEqual({ ...n, over: 'l1::top' });
    expect(newSessionAfter(newSessionAfter(n, 'l1::top'), 'l1::other')).toBeNull();
  });

  it('keeps what you write wherever it starts, apart from what one opened on a prompt has', () => {
    expect([newSessionDraft({}), newSessionDraft({ todos: ['t1'] })]).toEqual(['new', 'new']);
    expect([newSessionDraft({ prompt: 'Ship it', todos: ['t1', 't2'] }), newSessionDraft({ prompt: '' })]).toEqual(['new:t1,t2', 'new:']);
  });

  it('is set as a start was, for one that fails', () => {
    const spec = { laneId: 'l1', account: 'work', place: 'background' as const, prompt: 'Fix it', model: null, effort: 'high', worktree: true, todos: ['t1'], incognito: true };
    expect(askOf(spec, null)).toEqual({ laneId: 'l1', agent: null, effort: 'high', place: 'background', newWorktree: true, incognito: true, todos: ['t1'] });
  });

  it('takes what a start answers only for the open that sent it', () => {
    const n = shown('l1::a');
    const sent = forOpen(n, 1, (x) => ({ ...x, sending: { written: 'Fix it', account: 'work', at: 1 } }));
    expect(sent?.sending?.written).toBe('Fix it');
    // Another opened since: a late answer leaves it as it is, and closes nothing.
    const newer = { ...n, opened: 2 };
    expect(forOpen(newer, 1, () => null)).toBe(newer);
    expect(forOpen(newer, 1, (x) => ({ ...x, error: 'late' }))).toBe(newer);
    expect(forOpen(null, 1, () => n)).toBeNull();
    expect(forOpen(n, 1, () => null)).toBeNull();
  });

  it('finds the worktree that lists the session a send started', () => {
    const started = fx.session({ key: 'claude:work:abc' });
    const home = fx.lane({ id: 'l2', sessions: [started] });
    const lanes = [fx.lane({ id: 'l1', sessions: [fx.session({ key: 'claude:work:other' })] }), home];
    expect(listedIn(lanes, 'claude:work:abc')).toBe(home);
    expect(listedIn(lanes, 'claude:work:not-yet')).toBeNull();
  });
});

describe('a start the quick panel shows as it starts', () => {
  it('is one where nothing of its own opens, with the switch on, or off with ⌥ held this once', () => {
    for (const place of ['background', 'codealong'] as const) {
      expect([showsStart(place, true, false), showsStart(place, false, true)], place).toEqual([true, true]);
      expect([showsStart(place, false, false), showsStart(place, true, true)], place).toEqual([false, false]);
    }
  });

  it('is never one whose terminal or app comes forward by itself', () => {
    for (const place of ['terminal', 'claude-app', 'codex-app', null] as const) {
      expect([showsStart(place, true, false), showsStart(place, false, true)], String(place)).toEqual([false, false]);
    }
  });
});
