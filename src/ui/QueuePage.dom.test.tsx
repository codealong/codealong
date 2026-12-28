// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, engine } from '../testing/dom';
import { createRoot, type Root } from 'react-dom/client';
import { ALL_PROJECTS } from '../quick';
import * as fx from '../testing/fixtures';
import type { Board } from '../types';
import { QueuePage } from './QueuePage';

let root: Root | undefined;
beforeEach(() => engine.answer('desktop_pins', () => []));
afterEach(() => {
  act(() => root?.unmount());
  root = undefined;
  document.body.innerHTML = '';
});

/** The page on `board`, with voice off, so no Talk, and what its settings button opened. */
function mount(board: Board | null) {
  const el = document.body.appendChild(document.createElement('div'));
  const onSettings = vi.fn();
  const none = () => {};
  root = createRoot(el);
  act(() => root!.render(<QueuePage engineBoard={board} board={board} devices={null} deviceLanes={[]} project={ALL_PROJECTS} loading={!board || board.loading} lines="one" onLines={none} reveal={none} setView={none} onSettings={onSettings} onResize={none} />));
  return { button: el.querySelector<HTMLButtonElement>('.ca-listbar .ca-queue-settings')!, talk: el.querySelector('.ca-queue-talk'), onSettings };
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
