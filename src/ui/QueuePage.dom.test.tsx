// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, engine } from '../testing/dom';
import { createRoot, type Root } from 'react-dom/client';
import { ALL_PROJECTS } from '../quick';
import * as fx from '../testing/fixtures';
import type { Board } from '../types';
import { ringsOf } from './QueueEnd';
import { QueuePage } from './QueuePage';

// The card and the rows use both, which jsdom omits.
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver;
Element.prototype.scrollIntoView ??= () => {};

let root: Root | undefined;
beforeEach(() => engine.answer('desktop_pins', () => []));
afterEach(() => {
  act(() => root?.unmount());
  root = undefined;
  document.body.innerHTML = '';
});

/** The page on `board`, with voice off, so no Talk, what its settings button opened and what it
 *  showed elsewhere. `put` gives it another board. */
function mount(board: Board | null) {
  const el = document.body.appendChild(document.createElement('div'));
  const onSettings = vi.fn();
  const reveal = vi.fn();
  const none = () => {};
  root = createRoot(el);
  const put = (b: Board | null) =>
    act(() => root!.render(<QueuePage engineBoard={b} board={b} devices={null} deviceLanes={[]} project={ALL_PROJECTS} loading={!b || b.loading} lines="one" onLines={none} reveal={reveal} setView={none} onSettings={onSettings} onResize={none} />));
  put(board);
  return { el, put, reveal, button: el.querySelector<HTMLButtonElement>('.ca-listbar .ca-queue-settings')!, talk: el.querySelector('.ca-queue-talk'), onSettings };
}

const queue = (newest_first: boolean) => ({ order: ['needs', 'unread'], due_within: 0, newest_first });

describe('the Queue page’s way to its settings', () => {
  it('is at its head with nothing waiting and no Talk, and opens them at a click', () => {
    const { button, talk, onSettings } = mount(fx.board({ lanes: [], queue: queue(false) }));
    expect(talk).toBeNull();
    expect(button.disabled).toBe(false);
    act(() => button.click());
    expect(onSettings).toHaveBeenCalledTimes(1);
  });

  it('keeps the order in the gear’s tooltip and accessible name, out of the header text', () => {
    const said = (b: HTMLButtonElement) => [b.textContent, b.title, b.getAttribute('aria-label')];
    expect(said(mount(fx.board({ queue: queue(false) })).button)).toEqual(['', 'Queue settings: Longest wait first', 'Queue settings: Longest wait first']);
    act(() => root!.unmount());
    expect(said(mount(fx.board({ queue: queue(true) })).button)).toEqual(['', 'Queue settings: Most recent first', 'Queue settings: Most recent first']);
  });

  // The engine's first board has the default order whatever yours is (engine.rs `starting_board`).
  it.each([
    ['there is a board', null],
    ['the board is read', fx.board({ loading: true, queue: queue(false) })],
  ])('is the gear alone, still named, until %s', (_until, board) => {
    const { button } = mount(board);
    expect([button.textContent, button.getAttribute('aria-label'), !!button.querySelector('svg')]).toEqual(['', 'Queue settings', true]);
  });
});

describe('the Queue page with nothing waiting', () => {
  const working = (n: number) => Array.from({ length: n }, (_, i) => fx.session({ key: `claude:claude:busy${i}`, title: `Busy ${i}`, status: 'working' }));
  const asks = fx.session({ key: 'claude:claude:asks', title: 'Pick a queue', status: 'needs' });
  const on = (...sessions: ReturnType<typeof fx.session>[]) => fx.board({ lanes: [fx.lane({ sessions })], queue: queue(false) });
  const end = (el: HTMLElement) => el.querySelectorAll('.ca-queue-end');
  const text = (el: HTMLElement, of: string) => el.querySelector(of)?.textContent ?? null;

  it('counts the sessions at work and leads to all of them, and lists none', () => {
    const { el, reveal } = mount(on(...working(3)));
    expect(el.querySelectorAll('.ca-queuerow')).toHaveLength(0);
    expect(el.textContent).not.toContain('Busy 0');
    expect(text(el, '.ca-queue-end-working')).toBe('3 sessions working');
    expect(el.querySelectorAll('.ca-orbit > i')).toHaveLength(3);
    // Said once: the foot has only what the end leaves out.
    expect(el.querySelector('.ca-queue-foot')).toBeNull();
    act(() => el.querySelector<HTMLButtonElement>('.ca-queue-end-sessions')!.click());
    expect(reveal.mock.calls).toEqual([[{ kind: 'view', view: 'sessions' }]]);
  });

  it('is the page’s whole width, one end and no card, until something waits', () => {
    const { el, put } = mount(on(...working(1)));
    const alone = () => [el.querySelector('.ca-queue')!.classList.contains('is-alone'), end(el).length, !!el.querySelector('.ca-waiting'), !!el.querySelector('.ca-resizer')];
    expect(alone()).toEqual([true, 1, false, false]);
    expect(text(el, '.ca-queue-end-working')).toBe('1 session working');
    put(on(...working(1), asks));
    expect(alone()).toEqual([false, 0, true, true]);
    expect([...el.querySelectorAll('.ca-queuerow .ca-lane-headline')].map((t) => t.textContent)).toEqual(['Pick a queue']);
    // Answered elsewhere: its card stays, and the list beside it says nothing waits.
    put(on(...working(1), { ...asks, status: 'working' }));
    expect(alone()).toEqual([false, 1, true, true]);
    expect(end(el)[0].closest('.ca-queue')).not.toBeNull();
    expect(text(el, '.ca-queue-end-working')).toBe('2 sessions working');
  });

  it('has the way to every session with none at work, and no count of none', () => {
    const { el } = mount(on());
    expect(text(el, '.ca-queue-end-sessions')).toBe('View all sessions');
    expect(el.querySelectorAll('.ca-orbit > i')).toHaveLength(0);
  });
});

describe('the lights round the end of what waits', () => {
  it('are one a session at work, spread over the rings, and no more than those hold', () => {
    expect([0, 1, 2, 3, 5, 12, 40].map(ringsOf)).toEqual([[0, 0, 0], [0, 0, 1], [0, 1, 1], [1, 1, 1], [1, 2, 2], [3, 4, 5], [3, 4, 5]]);
  });
});
