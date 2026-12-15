// @vitest-environment jsdom
import { engine } from '../testing/dom';
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { BEHIND_MS } from '../pulse';
import type { Pulse as PulseNow, PulseCard } from '../types';
import { Pulse } from './Pulse';

const NOW = 1_790_000_000_000;
let cleanup: (() => void) | null = null;
const realResizeObserver = globalThis.ResizeObserver;

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(NOW);
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof ResizeObserver;
});

afterEach(() => {
  cleanup?.();
  cleanup = null;
  hide(false);
  globalThis.ResizeObserver = realResizeObserver;
  vi.useRealTimers();
});

function hide(hidden: boolean) {
  Object.defineProperty(document, 'hidden', { configurable: true, get: () => hidden });
  document.dispatchEvent(new Event('visibilitychange'));
}

const beating = (over: Partial<PulseNow> = {}): PulseNow => ({
  beats: [
    { at: NOW - BEHIND_MS - 12_000, account: 'claude', output: 30 },
    { at: NOW - BEHIND_MS - 5_000, account: 'work', output: 900 },
  ],
  perMinute: 41,
  perSecond: 314,
  lastAt: NOW - BEHIND_MS - 5_000,
  asOf: NOW - 1_000,
  ...over,
});

const CARD: PulseCard = {
  hour: { calls: 2441, sessions: 31, output: 1_129_786, prompt: 400_000_000, cacheRead: 394_000_000, api: 38.42, unpriced: 0 },
  day: { calls: 31_200, sessions: 74, output: 9_820_000, prompt: 5e9, cacheRead: 4.9e9, api: 612.5, unpriced: 0 },
  peakPerSecond: 521.4,
  busiest: { key: 'claude:claude:a', output: 18_400, title: 'Fix the parser' },
  models: [{ key: 'claude-opus-5-5', output: 812_000 }],
};

async function mount() {
  const opened = vi.fn();
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  cleanup = () => {
    act(() => root.unmount());
    host.remove();
  };
  act(() => root.render(<Pulse order={['claude', 'work']} onOpen={opened} />));
  await act(() => vi.advanceTimersByTimeAsync(0));
  const button = host.querySelector<HTMLButtonElement>('.ca-pulse')!;
  button.getClientRects = () => [new DOMRect(1300, 870, 96, 22)] as unknown as DOMRectList;
  return { host, button, opened };
}

async function rest(on: HTMLElement) {
  await act(async () => {
    on.dispatchEvent(new MouseEvent('mouseover', { bubbles: true, relatedTarget: document.body }));
    await vi.advanceTimersByTimeAsync(400);
  });
  return document.querySelector<HTMLElement>('.ca-pulsecard');
}

describe('the heartbeat', () => {
  it('beats once for each call, in its account’s color in the Analytics window', async () => {
    engine.answer('pulse', beating());
    const { host, button } = await mount();
    const beats = Array.from(host.querySelectorAll<SVGPathElement>('.ca-pulse-beat'));
    expect(beats.map((p) => p.style.stroke)).toEqual(['var(--chart-1)', 'var(--chart-2)']);
    expect(button.classList.contains('is-flat')).toBe(false);
    expect(button.getAttribute('aria-label')).toBe('Heartbeat: 41 model calls a minute, 314 tokens a second. Show Analytics');
  });

  it('leaves out a busiest session the board doesn’t list', async () => {
    engine.answer('pulse', beating());
    engine.answer('pulse_card', { ...CARD, busiest: { key: 'claude:claude:gone', output: 900 } });
    const { button } = await mount();
    const card = await rest(button);
    expect(card?.textContent).toContain('2,441 calls');
    expect(card?.textContent).not.toContain('Busiest now');
  });

  it('lies flat with no calls, and its card says when the last was', async () => {
    engine.answer('pulse', beating({ beats: [], perMinute: 0, perSecond: 0, lastAt: NOW - 5 * 60_000 }));
    engine.answer('pulse_card', CARD);
    const { host, button } = await mount();
    expect(host.querySelectorAll('.ca-pulse-beat')).toHaveLength(0);
    expect(button.classList.contains('is-flat')).toBe(true);
    const card = await rest(button);
    expect(card?.textContent).toContain('Flatline');
    expect(card?.textContent).toContain('the last was 5m ago');
  });

  it('asks every couple of seconds while the window’s shown, and not while it’s hidden', async () => {
    engine.answer('pulse', beating());
    await mount();
    expect(engine.sent('pulse')).toHaveLength(1);
    await act(() => vi.advanceTimersByTimeAsync(2_000));
    expect(engine.sent('pulse')).toHaveLength(2);
    act(() => hide(true));
    await act(() => vi.advanceTimersByTimeAsync(10_000));
    expect(engine.sent('pulse')).toHaveLength(2);
    act(() => hide(false));
    await act(() => vi.advanceTimersByTimeAsync(0));
    expect(engine.sent('pulse')).toHaveLength(3);
  });

  it('moves while a beat is on it, and stops once the last has gone past its left end', async () => {
    engine.answer('pulse', beating({ beats: [{ at: NOW - BEHIND_MS - 1_000, account: 'claude', output: 500 }] }));
    const { host } = await mount();
    const d = () => host.querySelector('.ca-pulse-beat')?.getAttribute('d') ?? null;
    const before = d();
    await act(() => vi.advanceTimersByTimeAsync(500));
    expect(d()).not.toBe(before);
    // Twenty seconds on, it's gone off the left end, and nothing redraws the flat line.
    engine.answer('pulse', beating({ beats: [{ at: NOW - BEHIND_MS - 1_000, account: 'claude', output: 500 }], perMinute: 0 }));
    await act(() => vi.advanceTimersByTimeAsync(21_000));
    expect(d()).toBeNull();
  });

  it('opens the Analytics window on a click, and its card shows the hour, the busiest session to show and what it comes to', async () => {
    engine.answer('pulse', beating());
    engine.answer('pulse_card', CARD);
    const { button, opened } = await mount();
    const card = await rest(button);
    const text = card?.textContent ?? '';
    for (const said of ['41 beats a minute', 'Fix the parser', '314 tokens a second', '521 a second', '2,441 calls by 31 sessions', '99% of what the hour’s prompts sent', '$38.42 the last hour, $612.50 the last day', 'claude-opus-5-5 72%', 'As fast as 202 people typing flat out', 'A novel every 6 minutes', 'War and Peace 13 times over']) {
      expect(text).toContain(said);
    }
    await act(async () => card!.querySelector<HTMLButtonElement>('.ca-pulsecard-session')!.click());
    expect(engine.sent('show_main')).toEqual([{ reveal: { kind: 'session', laneId: '', key: 'claude:claude:a' } }]);
    expect(document.querySelector('.ca-pulsecard')).toBeNull();
    act(() => button.click());
    expect(opened).toHaveBeenCalledTimes(1);
  });
});
