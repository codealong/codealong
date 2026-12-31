// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, mountHook } from '../testing/dom';
import { cardHeight, fitHeight, HEIGHT, MARGIN, useSettled } from './useQuickSize';

// The quick panel's card is as tall as what's in it, and holds still while you type. The page's own
// layout is the browser's to check (scripts/preview/quick-size-check.js).
describe('the card’s height', () => {
  const at = (over: Partial<Parameters<typeof fitHeight>[0]> = {}) => fitHeight({ content: 300, menu: 0, now: 0, settled: true, most: HEIGHT, ...over });

  it('is what’s in it, and no more than the most it can be', () => {
    expect([at(), at({ content: 212.4 }), at({ content: 2000 })]).toEqual([300, 213, HEIGHT]);
  });

  it('is never less than it was while what’s typed hasn’t settled, though it grows, and lets go once it has', () => {
    expect([at({ now: 500, settled: false }), at({ now: 200, settled: false }), at({ now: 500 })]).toEqual([500, 300, 300]);
  });

  it('holds the menu open over it, within the most it can be', () => {
    expect([at({ menu: 470 }), at({ menu: 120 }), at({ menu: 900 })]).toEqual([470, 300, HEIGHT]);
  });

  it('keeps to the screen’s room for the window, which has the shadow’s round the card', () => {
    expect([cardHeight(null), cardHeight(2000), cardHeight(400)]).toEqual([HEIGHT, HEIGHT, 400 - 2 * MARGIN]);
  });
});

describe('whether what’s typed has settled', () => {
  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => void vi.useRealTimers());
  const wait = (ms: number) => act(() => void vi.advanceTimersByTime(ms));

  it('is once you’ve paused, afresh at every key, and at once with nothing typed', () => {
    const typed = { text: '', routing: false };
    const settled = mountHook(() => useSettled(typed.text, typed.routing));
    expect(settled.current).toBe(true);
    typed.text = 'fix';
    settled.rerender();
    expect(settled.current).toBe(false);
    wait(300);
    typed.text = 'fix the';
    settled.rerender();
    wait(300);
    expect(settled.current).toBe(false);
    wait(150);
    expect(settled.current).toBe(true);
    // A letter taken out and put back is typing too, though it's what you'd paused on.
    typed.text = 'fix th';
    settled.rerender();
    typed.text = 'fix the';
    settled.rerender();
    expect(settled.current).toBe(false);
    wait(400);
    expect(settled.current).toBe(true);
    typed.text = '';
    settled.rerender();
    expect(settled.current).toBe(true);
  });

  it('isn’t while Jev works out who could take it', () => {
    const typed = { text: 'fix the login page', routing: true };
    const settled = mountHook(() => useSettled(typed.text, typed.routing));
    wait(2000);
    expect(settled.current).toBe(false);
    typed.routing = false;
    settled.rerender();
    expect(settled.current).toBe(true);
  });
});
