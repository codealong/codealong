// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act } from '../testing/dom';
import { createElement, createRef } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { framesOf, heldBy, ListGlide, moveOf, noteDrop, type RowPlaces } from './ListGlide';

const ROW = 50;
const at = (...keys: string[]): RowPlaces => new Map(keys.map((k, i) => [k, { top: i * ROW, height: ROW }]));

describe('heldBy', () => {
  it('goes as far as the rows in view did when one comes in above them', () => {
    const before = new Map([...at('x', 'a', 'b', 'c')].map(([k, s]) => [k, { ...s, top: s.top - 60 }]));
    const after = new Map([...at('new', 'x', 'a', 'b', 'c')].map(([k, s]) => [k, { ...s, top: s.top - 60 }]));
    expect(heldBy(before, after, 200)).toBe(ROW);
  });

  it('leaves the view where it is as the heading at its top is opened or folded', () => {
    const folded = at('head', 'after', 'last');
    const opened = new Map([['head', { top: 0, height: ROW }], ['new', { top: ROW, height: ROW }], ['after', { top: 5 * ROW, height: ROW }], ['last', { top: 6 * ROW, height: ROW }]]);
    expect(heldBy(folded, opened, 400)).toBe(0);
    expect(heldBy(opened, folded, 400)).toBe(0);
  });

  it('doesn’t follow a row that left the view on its own', () => {
    const before = at('a', 'b', 'c');
    expect(heldBy(before, new Map([['a', { top: 900, height: ROW }], ['b', { top: 0, height: ROW }], ['c', { top: ROW, height: ROW }]]), 200)).toBe(-ROW);
    expect(heldBy(before, new Map([['a', { top: 900, height: ROW }], ['b', { top: ROW, height: ROW }], ['c', { top: 2 * ROW, height: ROW }]]), 200)).toBe(0);
    expect(heldBy(new Map(), at('a'), 200)).toBe(0);
  });
});

describe('moveOf', () => {
  const place = (top: number) => ({ top, height: ROW });
  it('slides a row to its place, the one that goes farthest over the ones that make way', () => {
    expect(moveOf(place(100), place(150), 600)).toEqual({ by: -50 });
    expect(moveOf(place(200), place(0), 600)).toEqual({ by: 200 });
    // A heading and a row came in above them, so these go more than a row's height too.
    const over = (by: number) => Number(framesOf({ by })[0].zIndex);
    expect(over(200)).toBeGreaterThan(over(-90));
    expect(over(-200)).toBeGreaterThan(over(90));
  });
  it('fades in one that’s new, or from too far to follow', () => {
    expect(moveOf(undefined, place(100), 600)).toBe('fades');
    expect(moveOf(place(-900), place(100), 600)).toBe('fades');
  });
  it('leaves alone one that’s still, or out of view', () => {
    expect(moveOf(place(100), place(100.4), 600)).toBeNull();
    expect(moveOf(undefined, place(700), 600)).toBeNull();
    expect(moveOf(place(800), place(850), 600)).toBeNull();
  });
});

describe('ListGlide', () => {
  let root: Root;
  let host: HTMLElement;
  const ran: { id: string; frames: Keyframe[] }[] = [];
  const scroller = createRef<HTMLDivElement>();
  const list = createRef<HTMLDivElement>();
  beforeEach(() => {
    ran.length = 0;
    // A page that lays its rows out one under another, as jsdom doesn't.
    vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
      const i = [...(list.current?.children ?? [])].indexOf(this);
      const top = i < 0 ? 0 : i * ROW - (scroller.current?.scrollTop ?? 0);
      return { top, height: ROW, bottom: top + ROW } as DOMRect;
    });
    vi.spyOn(Element.prototype, 'clientHeight', 'get').mockReturnValue(400);
    Element.prototype.animate = function (this: Element, frames) {
      ran.push({ id: this.id, frames: frames as Keyframe[] });
      return { cancel: () => {} } as Animation;
    };
    host = document.body.appendChild(document.createElement('div'));
    root = createRoot(host);
  });
  afterEach(() => {
    act(() => root.unmount());
    host.remove();
    vi.restoreAllMocks();
    delete (Element.prototype as { animate?: unknown }).animate;
  });
  const show = (keys: string[], scene = 's') =>
    act(() =>
      root.render(
        createElement('div', { ref: scroller }, createElement('div', { ref: list }, createElement(ListGlide, { list, scroller, order: keys.join(), scene, children: keys.map((k) => createElement('div', { key: k, id: k, className: 'ca-lane' })) }))),
      ),
    );

  it('slides rows to their new places as the order changes, and fades in a new one', () => {
    show(['a', 'b', 'c']);
    expect(ran).toEqual([]);
    show(['c', 'a', 'b', 'd']);
    expect(ran.map((r) => [r.id, r.frames[0].transform ?? r.frames[0].opacity])).toEqual([
      ['c', 'translateY(100px)'],
      ['a', 'translateY(-50px)'],
      ['b', 'translateY(-50px)'],
      ['d', 0],
    ]);
  });

  it('just shows a list you sorted or searched another way, and moves nothing for less motion', () => {
    show(['a', 'b']);
    show(['b', 'a'], 'another');
    expect(ran).toEqual([]);
    window.matchMedia = ((q: string) => ({ matches: q.includes('reduce') })) as unknown as typeof window.matchMedia;
    show(['a', 'b'], 'another');
    expect(ran).toEqual([]);
    delete (window as { matchMedia?: unknown }).matchMedia;
  });

  it('has a row you dropped where you dropped it', () => {
    vi.useFakeTimers({ now: 1_790_200_000_000 });
    show(['a', 'b', 'c']);
    noteDrop();
    show(['c', 'a', 'b']);
    expect(ran).toEqual([]);
    // What the board does later slides again.
    vi.setSystemTime(1_790_200_002_000);
    show(['a', 'b', 'c']);
    expect(ran).not.toEqual([]);
    vi.useRealTimers();
  });

  it('keeps the rows you scrolled to where they are as one comes in above', () => {
    show(['a', 'b', 'c', 'd']);
    scroller.current!.scrollTop = 60;
    show(['new', 'a', 'b', 'c', 'd']);
    expect(scroller.current!.scrollTop).toBe(110);
    expect(ran.filter((r) => r.id !== 'new')).toEqual([]);
    // At its top it shows what comes in.
    scroller.current!.scrollTop = 0;
    show(['newer', 'new', 'a', 'b', 'c', 'd']);
    expect(scroller.current!.scrollTop).toBe(0);
  });
});
