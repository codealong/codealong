// @vitest-environment jsdom
import { engine } from '../testing/dom';
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { BEHIND_MS, RUN_FRAMES, RUN_MS, STRIP_W, TRACE_W } from '../pulse';
import type { Load, Pulse as PulseNow, PulseCard } from '../types';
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
  delete (Element.prototype as { animate?: unknown }).animate;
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
  plans: [{ account: 'work', asOf: NOW, bars: [null, 0, 1, 2, 1, 1, 2, 1, 3, 2, 2, 1.5], hour: null }],
  hour: { calls: 2441, sessions: 31, output: 1_129_786, prompt: 400_000_000, cacheRead: 394_000_000, api: 38.42, unpriced: 0 },
  day: { calls: 31_200, sessions: 74, output: 9_820_000, prompt: 5e9, cacheRead: 4.9e9, api: 612.5, unpriced: 0 },
  peakPerSecond: 521.4,
  busiest: { key: 'claude:claude:a', output: 18_400, title: 'Fix the parser' },
  models: [
    { key: 'claude-opus-5-5', output: 812_000, accounts: [{ key: 'work', output: 609_000 }, { key: 'claude', output: 203_000 }] },
    { key: 'gpt-6.3', output: 203_000, accounts: [{ key: 'codex', output: 203_000 }] },
    { key: 'claude-haiku-5-5-20260901', output: 8_000, accounts: [{ key: 'claude', output: 8_000 }] },
  ],
  rest: [{ key: 'work', output: 106_786 }],
};

const calm: Load = { level: 'calm', perCpu: 0.4, cpus: 10, memoryFree: 60, memoryShort: false };

async function mount(load?: Load) {
  const opened = vi.fn();
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  cleanup = () => {
    act(() => root.unmount());
    host.remove();
  };
  const render = (reading?: Load) => act(() => root.render(<Pulse order={['claude', 'work']} onOpen={opened} load={reading} />));
  render(load);
  await act(() => vi.advanceTimersByTimeAsync(0));
  const button = host.querySelector<HTMLButtonElement>('.ca-pulse')!;
  button.getClientRects = () => [new DOMRect(1300, 870, 116, 22)] as unknown as DOMRectList;
  return { host, button, opened, render };
}

interface FakeRun {
  on: Element;
  frames: Keyframe[];
  options: KeyframeAnimationOptions;
  currentTime: number | null;
  onfinish: (() => void) | null;
  cancelled: boolean;
  cancel(): void;
}

/** Runs as the window system would play them, as a WebKit page has them (jsdom has none). */
function playable(): FakeRun[] {
  const runs: FakeRun[] = [];
  (Element.prototype as { animate?: unknown }).animate = function (this: Element, frames: Keyframe[], options: KeyframeAnimationOptions) {
    const run: FakeRun = { on: this, frames, options, currentTime: null, onfinish: null, cancelled: false, cancel: () => void (run.cancelled = true) };
    runs.push(run);
    return run;
  };
  return runs;
}

/** Where a beat’s color starts, on the strip it's drawn on. */
const leftOf = (p: Element | null | undefined) => Number(p?.getAttribute('offset')) * STRIP_W;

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
    const beats = Array.from(host.querySelectorAll<SVGStopElement>('.ca-pulse-beat'));
    expect(beats.map((p) => p.style.stopColor)).toEqual(['var(--chart-1)', 'var(--chart-2)']);
    expect(button.classList.contains('is-flat')).toBe(false);
    expect(button.getAttribute('aria-label')).toBe('Heartbeat: 41 model calls a minute, 314 tokens a second. Show Analytics');
  });

  it('colors the tip with the current load without restarting the beats or opening another card', async () => {
    engine.answer('pulse', beating());
    engine.answer('pulse_card', CARD);
    const runs = playable();
    const { host, button, render } = await mount(calm);
    expect(button.querySelector('.ca-ember')).not.toBeNull();
    expect(button.classList.contains('is-calm')).toBe(true);
    expect(host.querySelector('.ca-load.is-bar')).toBeNull();
    const card = await rest(button);
    expect(card?.textContent).toContain('41 calls/min');
    expect(card?.textContent).toContain('4 of 10 busy');
    render({ ...calm, level: 'busy', perCpu: 1.4 });
    expect(button.classList.contains('is-busy')).toBe(true);
    expect(button.textContent).toBe('');
    render({ ...calm, level: 'strained', perCpu: 4 });
    expect(button.classList.contains('is-strained')).toBe(true);
    expect(button.textContent).toBe('');
    expect(card?.textContent).toContain('Strained');
    expect(button.getAttribute('aria-label')).toContain('This machine is strained');
    expect(card?.querySelector('.ca-loadbar')?.getAttribute('title')).toContain('All 10 busy, 3 more tasks waiting for each');
    expect(document.querySelectorAll('.ca-hovercard')).toHaveLength(1);
    expect(runs).toHaveLength(2);
    expect(runs.some((r) => r.cancelled)).toBe(false);
    render(undefined);
    expect(button.querySelector('.ca-ember')).toBeNull();
    expect(button.querySelector('.ca-pulse-beat')).not.toBeNull();
    expect(card?.querySelector('.ca-loadbar')).toBeNull();
  });

  it('times the faint glow to a call, independently of the scrolling trace', async () => {
    engine.answer('pulse', beating({ beats: [{ at: NOW - BEHIND_MS + 500, account: 'work', output: 100 }] }));
    const runs = playable();
    await mount(calm);
    const halo = runs.find((r) => r.frames[0].opacity != null)!;
    expect(halo.options.easing).toBe('linear');
    expect(Number(halo.frames[0].offset) * RUN_MS - halo.currentTime!).toBeCloseTo(500);
  });

  it('shows disk pressure even on a flat line with a calm machine', async () => {
    engine.answer('pulse', beating({ beats: [], perMinute: 0, perSecond: 0 }));
    const { button, render } = await mount({ ...calm, disk: { size: 1e12, free: 40e9, level: 'busy' } });
    expect(button.classList.contains('is-busy')).toBe(true);
    expect(button.getAttribute('aria-label')).toContain('disk free, getting full');
    render({ ...calm, disk: { size: 1e12, free: 5e9, level: 'strained' } });
    expect(button.classList.contains('is-strained')).toBe(true);
    expect(button.textContent).toBe('');
    expect(button.getAttribute('aria-label')).toContain('disk free, almost full');
  });

  it('says how fast the machine receives and sends, once there is a rate to say', async () => {
    engine.answer('pulse', beating());
    const { button } = await mount(calm);
    const card = (await rest(button))!;
    expect(card.textContent).not.toContain('Network');
    engine.answer('pulse', beating({ network: { received: 4_240_000, sent: 0 } }));
    await act(() => vi.advanceTimersByTimeAsync(2_000));
    expect(card.querySelector('.ca-pulse-network')?.textContent).toBe('Network4.2 MB/s down0 KB/s up');
  });

  /** The tokens-by-model rows a card for `card` shows: each model's name, tokens and share. */
  async function modelRows(card: PulseCard) {
    engine.answer('pulse', beating());
    engine.answer('pulse_card', card);
    const { button } = await mount();
    const shown = (await rest(button))!;
    const texts = (of: string) => Array.from(shown.querySelectorAll(of), (el) => el.textContent);
    const [tokens, shares] = [texts('.ca-pulse-tokens'), texts('.ca-pulse-share')];
    return { shown, rows: texts('.ca-pulse-modelname').map((name, i) => [name, tokens[i], shares[i]]) };
  }

  it('lists the hour’s tokens by model in place of plan usage, the rest as Other, coming to the hour’s total', async () => {
    const { shown, rows } = await modelRows(CARD);
    expect(rows).toEqual([['Opus 5.5', '812K', '72%'], ['gpt-6.3', '203K', '18%'], ['Haiku 5.5', '8K', '<1%'], ['Other', '107K', '9%']]);
    const models = shown.querySelector('.ca-pulse-models')!;
    expect(models.textContent).toContain('Tokens by modelWritten in the last hour');
    expect(models.closest('details')).toBeNull();
    expect(models.querySelector('.ca-pulse-modelname')?.getAttribute('title')).toBe('claude-opus-5-5');
    expect(models.querySelector('.ca-pulse-tokens')?.getAttribute('title')).toBe('812,000 tokens');
    // Said once, and the plans the engine still sends aren't shown.
    expect(shown.querySelector('details')?.textContent).not.toMatch(/Models|opus/i);
    expect(shown.textContent).not.toMatch(/plan usage|allowance/i);
  });

  it('draws each model’s bar in the heartbeat’s colors, a part for each account that wrote it, in the accounts’ order', async () => {
    const { shown } = await modelRows(CARD);
    const beats = Array.from(document.querySelectorAll<SVGStopElement>('.ca-pulse-beat'), (b) => b.style.stopColor);
    const bars = Array.from(shown.querySelectorAll('.ca-pulse-models .ca-meter-fill'), (fill) => Array.from(fill.querySelectorAll('i'), (i) => [i.style.background, Number(i.style.flexGrow)]));
    expect(beats).toEqual(['var(--chart-1)', 'var(--chart-2)']);
    // Codex isn't among the accounts with a color here: its beats and its bar are both Other's.
    expect(bars).toEqual([[[beats[0], 203_000], [beats[1], 609_000]], [['var(--line-strong)', 203_000]], [[beats[0], 8_000]], [[beats[1], 106_786]]]);
    expect(shown.querySelector('.ca-pulse-models .ca-meter-track')?.getAttribute('title')).toBe('work 609K · claude 203K');
  });

  it('keeps a plain bar for a machine that doesn’t say which accounts wrote a model', async () => {
    const { shown, rows } = await modelRows({ ...CARD, models: [{ key: 'gpt-6.3', output: 203_000, accounts: [] }], rest: [] });
    expect(rows.map(([name]) => name)).toEqual(['gpt-6.3', 'Other']);
    const fills = Array.from(shown.querySelectorAll<HTMLElement>('.ca-pulse-models .ca-meter-fill'));
    expect(fills.map((f) => f.childNodes.length)).toEqual([0, 0]);
    expect(fills[0].parentElement?.hasAttribute('title')).toBe(false);
  });

  it('has no Other when the models named wrote everything, and says so of a call with no model', async () => {
    const { rows } = await modelRows({ ...CARD, hour: { ...CARD.hour, output: 1_000 }, models: [{ key: 'gpt-6.3', output: 750, accounts: [] }, { key: '', output: 250, accounts: [] }], rest: [] });
    expect(rows).toEqual([['gpt-6.3', '750', '75%'], ['Unknown model', '250', '25%']]);
  });

  it('leaves the models out of an hour in which nothing was written', async () => {
    const { shown } = await modelRows({ ...CARD, hour: { ...CARD.hour, calls: 0, sessions: 0, output: 0 }, models: [], rest: [] });
    expect(shown.textContent).toContain('0 tokens written');
    expect(shown.querySelector('.ca-pulse-models')).toBeNull();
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
    expect(card?.textContent).toContain('The last was 5m ago');
  });

  it('shows the heartbeat by default, even before the first call', async () => {
    const { host, button } = await mount(calm);
    expect(button.classList.contains('is-flat')).toBe(true);
    expect(button.querySelector('.ca-ember')).not.toBeNull();
    expect(host.querySelector('.ca-load.is-bar')).toBeNull();
    engine.answer('pulse', beating());
    await act(() => vi.advanceTimersByTimeAsync(2_000));
    expect(button.querySelector('.ca-pulse-beat')).not.toBeNull();
  });

  it('keeps machine load available if the first read fails and retries on the next tick', async () => {
    engine.answer('pulse', () => { throw new Error('Ledger unavailable'); });
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    cleanup = () => {
      act(() => root.unmount());
      host.remove();
    };
    act(() => root.render(<Pulse order={[]} onOpen={() => {}} load={calm} />));
    await act(() => vi.advanceTimersByTimeAsync(0));
    expect(host.querySelector('.ca-load.is-bar')).not.toBeNull();
    engine.answer('pulse', beating());
    await act(() => vi.advanceTimersByTimeAsync(2_000));
    expect(host.querySelector('.ca-pulse')).not.toBeNull();
    expect(host.querySelector('.ca-load.is-bar')).toBeNull();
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

  it('moves by a run the window system plays, drawing again only for a reading, and stops once the last beat has gone', async () => {
    const played = playable();
    const slides = (arm: boolean) => played.filter((r) => !!r.on.closest('.ca-pulse-arm') === arm);
    /** The line's runs. The arm to the dot is the same line, so its strip has to slide in step. */
    const runs = () => {
      const at = (r: FakeRun) => [r.frames, r.options, r.currentTime, r.cancelled];
      expect(slides(true).map(at)).toEqual(slides(false).map(at));
      return slides(false);
    };
    const one = { at: NOW - BEHIND_MS - 2_000, account: 'claude', output: 500 };
    engine.answer('pulse', beating({ beats: [one] }));
    const { host } = await mount();
    const path = () => host.querySelector('.ca-pulse-beat');
    expect(runs()).toHaveLength(1);
    expect(runs()[0]).toMatchObject({ frames: RUN_FRAMES, options: { duration: RUN_MS, easing: 'linear' }, currentTime: 0, cancelled: false });
    // Between readings, and at one with nothing new, the page leaves the strip as it was drawn.
    const drawn = path();
    const d = host.querySelector('.ca-pulse-wave')?.getAttribute('d');
    const left = leftOf(drawn);
    await act(() => vi.advanceTimersByTimeAsync(4_000));
    expect(engine.sent('pulse')).toHaveLength(3);
    expect(path()).toBe(drawn);
    expect(host.querySelector('.ca-pulse-wave')?.getAttribute('d')).toBe(d);
    expect(runs()).toHaveLength(1);
    expect(runs()[0].cancelled).toBe(false);
    // Hidden, it stops; shown again, it carries on from where the run would be.
    act(() => hide(true));
    expect(runs()[0].cancelled).toBe(true);
    await act(() => vi.advanceTimersByTimeAsync(3_000));
    act(() => hide(false));
    await act(() => vi.advanceTimersByTimeAsync(0));
    expect(runs()).toHaveLength(2);
    expect(runs()[1].currentTime).toBe(7_000);
    // A run over, the strip's laid out again from now, the beat where it's got to.
    await act(async () => runs()[1].onfinish?.());
    expect(runs()).toHaveLength(3);
    expect(runs()[2].currentTime).toBe(0);
    expect(leftOf(path())).toBeCloseTo(left - (7_000 * TRACE_W) / 20_000, 0);
    // Twenty seconds on, it's gone off the left end, and nothing moves the flat line.
    await act(() => vi.advanceTimersByTimeAsync(21_000));
    expect(path()).toBeNull();
    expect(runs().at(-1)?.cancelled).toBe(true);
    const ran = runs().length;
    await act(() => vi.advanceTimersByTimeAsync(10_000));
    expect(runs()).toHaveLength(ran);
  });

  it('swells a beat out of the dot in both inks, only while it enters, leaving the strips running when it finishes', async () => {
    const runs = playable();
    engine.answer('pulse', beating({ beats: [{ at: NOW - BEHIND_MS + 500, account: 'atlas', output: 4_000 }] }));
    const { host } = await mount();
    const [line, arm] = Array.from(host.querySelectorAll('.ca-pulse-wave'));
    const swell = (of: Element) => of.querySelector('animate[attributeName="d"]');
    expect(swell(line)?.getAttribute('values')?.split(';').length).toBeGreaterThan(1);
    expect(arm.closest('.ca-pulse-arm')).not.toBeNull();
    expect(arm.innerHTML).toBe(line.innerHTML);
    expect(arm.getAttribute('d')).toBe(line.getAttribute('d'));
    await act(() => vi.advanceTimersByTimeAsync(4_000));
    expect([line, arm].map(swell)).toEqual([null, null]);
    expect(arm.getAttribute('d')).toBe(line.getAttribute('d'));
    expect(runs.map((r) => r.cancelled)).toEqual([false, false]);
  });

  it('swells each reading’s beats by an element of its own, never by handing new frames to one that’s playing', async () => {
    playable();
    const one = { at: NOW - BEHIND_MS + 3_000, account: 'atlas', output: 4_000 };
    engine.answer('pulse', beating({ beats: [one] }));
    const { host } = await mount();
    const swells = () => Array.from(host.querySelectorAll('.ca-pulse-wave animate'));
    const first = swells();
    const played = first.map((el) => el.getAttribute('values'));
    expect(first).toHaveLength(2);
    engine.answer('pulse', beating({ beats: [one, { at: NOW + 1_000, account: 'atlas', output: 4_000 }] }));
    await act(() => vi.advanceTimersByTimeAsync(2_000));
    const second = swells();
    expect(second).toHaveLength(2);
    // WebKit draws new frames as far along as the ones before them had got, until they begin.
    expect(first.map((el) => el.getAttribute('values'))).toEqual(played);
    expect(first.some((el) => el.isConnected || second.includes(el))).toBe(false);
    // Until the new ones begin, the line shows its own path: their first frame.
    for (const el of second) expect(el.parentElement!.getAttribute('d')).toBe(el.getAttribute('values')!.split(';')[0]);
  });

  it('with no run to play, as with reduced motion, moves at each reading and not between', async () => {
    engine.answer('pulse', beating({ beats: [{ at: NOW - BEHIND_MS - 1_000, account: 'claude', output: 500 }] }));
    const { host } = await mount();
    const d = () => host.querySelector('.ca-pulse-wave')?.getAttribute('d') ?? null;
    expect(host.querySelector('.ca-pulse-wave animate')).toBeNull();
    const before = d();
    await act(() => vi.advanceTimersByTimeAsync(1_000));
    expect(d()).toBe(before);
    await act(() => vi.advanceTimersByTimeAsync(1_000));
    expect(d()).not.toBe(before);
  });

  it('brings a call heard late in at the right end, but starts each time it’s shown with every beat where it was made', async () => {
    const early = { at: NOW - BEHIND_MS - 6_000, account: 'claude', output: 500 };
    engine.answer('pulse', beating({ beats: [early] }));
    const { host } = await mount();
    const paths = () => Array.from(host.querySelectorAll('.ca-pulse-beat'));
    expect(leftOf(paths()[0])).toBeLessThan(TRACE_W);
    // Heard at the next reading, nine seconds after it was made: it's put past the right end.
    const late = { at: NOW + 2_000 - 9_000, account: 'work', output: 900 };
    engine.answer('pulse', beating({ beats: [early, late] }));
    await act(() => vi.advanceTimersByTimeAsync(2_000));
    expect(paths()).toHaveLength(2);
    expect(leftOf(paths()[1])).toBeGreaterThanOrEqual(TRACE_W);
    // Hidden and shown again, the first reading draws each where it was made.
    act(() => hide(true));
    act(() => hide(false));
    await act(() => vi.advanceTimersByTimeAsync(0));
    expect(leftOf(paths()[1])).toBeLessThan(TRACE_W);
  });

  it('opens the Analytics window on a click, and its card shows the hour, the busiest session to show and what it comes to', async () => {
    engine.answer('pulse', beating());
    engine.answer('pulse_card', CARD);
    const { button, opened } = await mount();
    const card = await rest(button);
    const text = card?.textContent ?? '';
    for (const said of ['41 calls/min', 'Fix the parser', '314 tokens/s', '521 a second', '2,441 calls · 31 sessions', '99% of what the hour’s prompts sent', '$38.42 the last hour, $612.50 the last day', 'As fast as 202 people typing flat out', 'A novel every 6 minutes', 'War and Peace 13 times over']) {
      expect(text).toContain(said);
    }
    expect(card?.querySelector('details')?.open).toBe(false);
    act(() => card!.querySelector('summary')!.click());
    expect(card?.querySelector('details')?.open).toBe(true);
    await act(async () => card!.querySelector<HTMLButtonElement>('.ca-pulsecard-session')!.click());
    expect(engine.sent('show_main')).toEqual([{ reveal: { kind: 'session', laneId: '', key: 'claude:claude:a' } }]);
    expect(document.querySelector('.ca-pulsecard')).toBeNull();
    act(() => button.click());
    expect(opened).toHaveBeenCalledTimes(1);
  });
});
