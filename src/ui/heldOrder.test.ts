// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, mountHook } from '../testing/dom';
import { heldSections, HOLD_MS, MOVING_MS, noteListMove, useHeldOrder } from './heldOrder';

interface Row {
  key: string;
  says?: string;
  nested?: boolean;
}
const sec = (id: string, ...rows: (string | Row)[]) => ({ id, rows: rows.map((r): Row => (typeof r === 'string' ? { key: r } : r)) });
const keys = (secs: { id: string; rows: Row[] }[]) => secs.map((s) => `${s.id}: ${s.rows.map((r) => r.key).join(' ')}`);

describe('heldSections', () => {
  it('keeps the order rows were listed in, each saying what it does now', () => {
    const was = [sec('needs', 'a'), sec('working', 'b', 'c')];
    const now = [sec('needs', { key: 'c', says: 'Asks you' }), sec('working', 'a', 'b')];
    const held = heldSections(was, now);
    expect(keys(held)).toEqual(['needs: a', 'working: b c']);
    expect(held[1].rows[1].says).toBe('Asks you');
  });

  it('lets a row that’s gone go, its heading with the last of them, and has a new one wait', () => {
    expect(keys(heldSections([sec('needs', 'a'), sec('working', 'b')], [sec('working', 'b', 'new')]))).toEqual(['working: b']);
  });

  it('keeps a row where it’s listed under another, too', () => {
    const [s] = heldSections([sec('working', 'a', { key: 'h', nested: true })], [sec('working', 'a'), sec('needs', { key: 'h', says: 'Asks you' })]);
    expect(s.rows[1]).toMatchObject({ key: 'h', nested: true, says: 'Asks you' });
  });
});

describe('useHeldOrder', () => {
  beforeEach(() => void vi.useFakeTimers({ now: 1_790_200_000_000 }));
  afterEach(() => void vi.useRealTimers());
  const before = [sec('working', 'a', 'b')];
  const after = [sec('needs', 'b'), sec('working', 'a')];
  const list = (scene: unknown[] = ['all']) => mountHook((p: { now: typeof before; scene: unknown[] }) => useHeldOrder(p.now, p.scene), { now: before, scene });

  it('lists a new order at once while the pointer is elsewhere, or resting', () => {
    const l = list();
    l.rerender({ now: after, scene: ['all'] });
    expect(keys(l.current)).toEqual(['needs: b', 'working: a']);
  });

  it('holds it while the pointer moves over the list, and lists it once that rests', () => {
    const l = list();
    act(() => vi.advanceTimersByTime(5_000));
    noteListMove();
    l.rerender({ now: after, scene: ['all'] });
    expect(keys(l.current)).toEqual(['working: a b']);
    act(() => vi.advanceTimersByTime(MOVING_MS + 50));
    expect(keys(l.current)).toEqual(['needs: b', 'working: a']);
  });

  it('holds it a moment at most, however long the pointer moves', () => {
    const l = list();
    act(() => vi.advanceTimersByTime(5_000));
    noteListMove();
    l.rerender({ now: after, scene: ['all'] });
    let held = 0;
    for (let ms = 0; ms < HOLD_MS + 500; ms += 100) {
      act(() => {
        noteListMove();
        vi.advanceTimersByTime(100);
      });
      if (keys(l.current)[0] === 'working: a b') held = ms + 100;
    }
    expect(held).toBeGreaterThan(HOLD_MS - 700);
    expect(held).toBeLessThanOrEqual(HOLD_MS + 100);
    expect(keys(l.current)).toEqual(['needs: b', 'working: a']);
  });

  it('never holds what you chose to see, or did', () => {
    const l = list();
    act(() => vi.advanceTimersByTime(5_000));
    noteListMove();
    l.rerender({ now: after, scene: ['started'] });
    expect(keys(l.current)).toEqual(['needs: b', 'working: a']);
  });
});
