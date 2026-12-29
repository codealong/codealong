// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act } from '../testing/dom';
import { createRoot, type Root } from 'react-dom/client';
import { atWork, notchRows } from '../bar';
import { lineGroups, type LineLook } from '../queueLine';
import * as fx from '../testing/fixtures';
import type { BarItem } from '../types';
import { LineNames, QueueLine, type LineActs } from './QueueLine';

// What jsdom omits of what the line measures itself with, and the room it has: `room` points.
let room = 1000;
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver;
Object.defineProperty(document, 'fonts', { value: new EventTarget(), configurable: true });
Object.defineProperty(HTMLElement.prototype, 'clientWidth', { get: () => room, configurable: true });

let root: Root;
let el: HTMLElement;
beforeEach(() => {
  room = 1000;
  el = document.body.appendChild(document.createElement('div'));
  root = createRoot(el);
});
afterEach(() => {
  act(() => root.unmount());
  document.body.innerHTML = '';
});

const item = (key: string, group: BarItem['group'], over: Partial<BarItem> = {}) => fx.barItem({ key, title: `The ${key}`, group, emblem: { emoji: '🦜', name: 'Parrot' }, ...over });
const items = [item('asks', 'needs'), item('ended', 'unread'), item('held', 'working', { waiting: true }), item('runs', 'working'), item('plain', 'working', { emblem: undefined })];

function mount(shown: BarItem[], look: LineLook = 'open') {
  const acts = { of: vi.fn(() => ({})), more: vi.fn(), works: vi.fn() } satisfies LineActs;
  const line = { groups: lineGroups(notchRows(shown, [])), works: atWork(shown), now: 0, draggedKey: null, acts };
  act(() =>
    root.render(
      <>
        <QueueLine {...line} look={look} shownKey={null} />
        <LineNames {...line} />
      </>,
    ),
  );
  return acts;
}
const keys = (sel: string) => [...el.querySelectorAll<HTMLElement>(sel)].map((b) => b.dataset.key);

describe('what’s at work on the open notch’s line', () => {
  it('has a ring each with its emblem, those waiting on a command last and still, apart from what waits on you', () => {
    mount(items);
    expect(keys('.ca-line-kind > .ca-line-bead')).toEqual(['asks', 'ended']);
    expect(keys('.ca-line-rings > .ca-line-bead.is-working')).toEqual(['runs', 'plain', 'held']);
    expect(keys('.ca-line-bead.is-waiting')).toEqual(['held']);
    // One with no emblem goes by its title's first letter, as it does waiting on you.
    expect([...el.querySelectorAll('.ca-line-rings > .ca-line-bead')].map((b) => b.textContent)).toEqual(['🦜', 'T', '🦜']);
    expect(el.querySelector('.ca-line-dot')).toBeNull();
  });

  it('counts the ones there’s no room for, which a click lists', () => {
    room = 160;
    const many = [items[0], ...Array.from({ length: 9 }, (_, i) => item(`w${i}`, 'working'))];
    const acts = mount(many);
    const drawn = keys('.ca-line-rings > .ca-line-bead[data-key]');
    const more = el.querySelector<HTMLButtonElement>('.ca-line-rings > .is-more')!;
    expect(drawn.length).toBeGreaterThan(0);
    expect(more.textContent).toBe(`+${9 - drawn.length}`);
    act(() => more.click());
    expect(acts.works.mock.calls[0][0].map((i: BarItem) => i.key)).toEqual(many.slice(1 + drawn.length).map((i) => i.key));
    expect(acts.more).not.toHaveBeenCalled();
  });

  it('is a count of them in a ring that turns, with no room for any, still when none of them runs', () => {
    room = 0;
    const lone = () => [...el.querySelectorAll('.ca-line-rings > *')].map((b) => [b.textContent, b.classList.contains('is-waiting')]);
    mount(items);
    expect(lone()).toEqual([['3', false]]);
    mount([items[0], items[2], item('held too', 'working', { waiting: true })]);
    expect(lone()).toEqual([['2', true]]);
  });

  it('is lights on the floating bar', () => {
    mount(items, 'row');
    expect(keys('.ca-line-lights > .ca-line-light')).toEqual(['runs', 'plain', 'held']);
    expect(el.querySelector('.ca-line-rings')).toBeNull();
  });
});

describe('the open notch’s line', () => {
  it('names the one pointed at, and says how many of each there are with the names', () => {
    mount(items);
    expect([...el.querySelectorAll('.ca-line-count')].map((c) => c.textContent)).toEqual(['1 needs you', '1 your turn', '3 working']);
    expect(el.querySelector('.ca-line-named')).toBeNull();
    const ring = el.querySelector('.ca-line [data-key="runs"]')!;
    act(() => void ring.dispatchEvent(new PointerEvent('pointerover', { bubbles: true })));
    expect(el.querySelector('.ca-line-named > b')!.textContent).toBe('The runs');
    expect(el.querySelector('.ca-line')!.classList).toContain('is-naming');
    act(() => void ring.dispatchEvent(new PointerEvent('pointerout', { bubbles: true, relatedTarget: document.body })));
    expect(el.querySelector('.ca-line-named')).toBeNull();
  });
});
