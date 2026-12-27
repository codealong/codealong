// @vitest-environment jsdom
// The Queue page and a talk with the queue on one row (queueTalk.ts): the page goes where the talk
// does, the talk where you go, and neither sends the other back where it came from; and what of an
// act's time its button shows gone.
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, engine, mountHook, settle } from './testing/dom';
import { actGone, isQueueTalk, queueWith, useFollowTalk, useQueueTalk } from './queueTalk';
import type { CallNow, CallQueueAsk } from './types';

const talk = (at: string | null, id = 'c1'): CallNow =>
  ({ id, with: 'queue', name: 'Your queue', bot: false, face: null, account: 'codex', audioGoesTo: 'OpenAI', startedAt: 1, phase: 'listening', waitsFor: null, lines: [], ended: false, whyEnded: null, queue: { at, title: '', left: 3, dealt: 0, acts: [], asked: [], opened: 0, open: null } });

const asked = () => engine.sent('call_queue').map((a) => (a.ask as CallQueueAsk).show);

describe('the page and the talk', () => {
  const KEYS = ['a', 'b', 'c'];
  const show = vi.fn();
  const page = (first: { talk: CallNow | null; shown: string | null; keys?: string[] }) => mountHook((p: { talk: CallNow | null; shown: string | null; keys?: string[] }) => useFollowTalk(p.talk, p.keys ?? KEYS, p.shown, show), first);
  beforeEach(() => {
    show.mockReset();
    engine.answer('call_queue', () => null);
  });

  it('shows the row the talk comes to, and doesn’t send it there again', () => {
    const p = page({ talk: null, shown: 'a' });
    p.rerender({ talk: talk('c'), shown: 'a' });
    expect(show.mock.calls).toEqual([['c']]);
    p.rerender({ talk: talk('c'), shown: 'c' });
    p.rerender({ talk: talk('b'), shown: 'c' });
    p.rerender({ talk: talk('b'), shown: 'b' });
    expect([show.mock.calls, asked()]).toEqual([[['c'], ['b']], []]);
  });

  it('takes the talk to a row you go to, once', () => {
    const p = page({ talk: talk('a'), shown: 'a' });
    p.rerender({ talk: talk('a'), shown: 'b' });
    p.rerender({ talk: { ...talk('a'), lines: [{ mine: true, text: 'Hm', saying: false }] }, shown: 'b' });
    p.rerender({ talk: talk('b'), shown: 'b' });
    expect([asked(), show.mock.calls]).toEqual([['b'], []]);
  });

  it('isn’t moved by a talk that begins on nothing, nor moves it', () => {
    const p = page({ talk: null, shown: 'b' });
    p.rerender({ talk: talk(null), shown: 'b' });
    expect([show.mock.calls, asked()]).toEqual([[], []]);
    p.rerender({ talk: talk(null), shown: 'c' });
    expect(asked()).toEqual(['c']);
  });

  it('coming up while one is on, it goes to the talk’s row rather than have the talk come to its first', () => {
    const p = page({ talk: talk('b'), shown: null });
    p.rerender({ talk: talk('b'), shown: 'a' });
    p.rerender({ talk: talk('b'), shown: 'b' });
    expect([show.mock.calls, asked()]).toEqual([[['b']], []]);
  });

  it('stays where it is while the talk is on a row it hasn’t got, until it has', () => {
    const p = page({ talk: talk('a'), shown: 'a' });
    p.rerender({ talk: talk('z'), shown: 'a' });
    expect(show).not.toHaveBeenCalled();
    p.rerender({ talk: talk('z'), shown: 'a', keys: [...KEYS, 'z'] });
    expect([show.mock.calls, asked()]).toEqual([[['z']], []]);
  });

  it('asks nothing once it’s over', () => {
    const p = page({ talk: talk('a'), shown: 'a' });
    p.rerender({ talk: null, shown: 'a' });
    p.rerender({ talk: null, shown: 'b' });
    expect(asked()).toEqual([]);
  });
});

describe('the talk that’s on', () => {
  it('is the one with the queue, whoever’s, until it ends', async () => {
    const p = mountHook(() => useQueueTalk());
    await settle();
    act(() => engine.emit('call', { ...talk('a'), with: 'claude:claude:s1' }));
    expect(p.current).toBeNull();
    act(() => engine.emit('call', { ...talk('a'), with: 'queue:Northwind' }));
    expect(p.current?.queue?.at).toBe('a');
    act(() => engine.emit('call', { ...talk('a'), ended: true }));
    expect(p.current).toBeNull();
  });

  it('is with one project’s, or all of them', () => {
    expect([queueWith('All projects'), queueWith('Northwind')]).toEqual(['queue', 'queue:Northwind']);
    expect(['queue', 'queue:Northwind', 'queued', 'claude:claude:queue'].map((w) => isQueueTalk({ with: w }))).toEqual([true, true, false, false]);
  });
});

describe('an act’s time', () => {
  const of = (over: object) => ({ forMs: 8000, leftMs: 5000, at: 1000, held: false, ...over });
  it('goes on from when it was told, and stands still while held', () => {
    expect([actGone(of({}), 1000), actGone(of({}), 3000), actGone(of({}), 99_000)]).toEqual([3000, 5000, 8000]);
    expect(actGone(of({ held: true }), 99_000)).toBe(3000);
    // Clocks that differ, or an act given more than it had.
    expect([actGone(of({}), 0), actGone(of({ leftMs: 9000 }), 1000)]).toEqual([3000, 0]);
  });
});
