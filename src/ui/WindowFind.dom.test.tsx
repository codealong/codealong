// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act } from '../testing/dom';
import { useRef, useState } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import type { TranscriptItem, TranscriptPage } from '../types';
import { useThreadFind } from './ThreadFind';
import { WindowFind } from './WindowFind';

// A conversation read in three pages, as SessionThread.tsx has one: two say "lamp" further back
// than what's laid out, which says it twice.
const item = (cursor: number, text: string): TranscriptItem => ({ at: cursor, kind: 'agent', text, failed: false, cursor, n: 0 });
const NEWEST = [item(200, 'A lamp here.'), item(201, 'And a lamp there.')];
const EARLIER: Record<number, TranscriptPage> = {
  200: { items: [item(100, 'The middle lamp.')], before: 100, after: 200 },
  100: { items: [item(0, 'The first lamp.')], before: null, after: 100 },
};

/** Lays out the page before what shows, as scrolling up to its top does. */
let scrolledUp: () => void;
/** Holds a page asked for back from the window until it's let go, as a busy Mac does. */
let hold: ((lay: () => void) => void) | null;

function Conversation() {
  const scroller = useRef<HTMLDivElement>(null);
  const [{ items, before }, setLaid] = useState<{ items: TranscriptItem[]; before: number | null }>({ items: NEWEST, before: 200 });
  // Where the pages asked for so far begin, ahead of the render that lays them out.
  const from = useRef<number | null>(200);
  const lay = (pages: TranscriptPage[]) => setLaid((was) => ({ items: [...[...pages].reverse().flatMap((p) => p.items), ...was.items], before: pages[pages.length - 1].before }));
  scrolledUp = () => before !== null && lay([EARLIER[before]]);
  useThreadFind({
    key: 'claude:claude:lamps',
    scroller,
    roots: '.words',
    ready: true,
    read: 1,
    before,
    pageAt: (_key, at) => Promise.resolve(EARLIER[at]),
    show: (pages) => {
      if (pages[0].at !== from.current) return false;
      from.current = pages[pages.length - 1].page.before;
      const now = () => lay(pages.map((p) => p.page));
      if (hold) hold(now);
      else now();
      return true;
    },
  });
  return (
    <div ref={scroller}>
      {items.map((it) => (
        <p key={it.cursor} className="words">
          {it.text}
        </p>
      ))}
    </div>
  );
}

let root: Root;
const field = () => document.querySelector<HTMLInputElement>('.ca-findbar input')!;
const count = () => document.querySelector('.ca-findbar-count')?.textContent;
const pass = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const press = (init: KeyboardEventInit) => act(() => void (document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init })));
/** Every count the bar says from here on. */
function countsSaid(): string[] {
  const said: string[] = [];
  new MutationObserver(() => said.push(count() ?? '')).observe(document.querySelector('.ca-findbar-count')!, { childList: true, characterData: true, subtree: true });
  return said;
}
async function find(words: string) {
  await press({ key: 'f', code: 'KeyF', metaKey: true });
  await act(() => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(field(), words);
    field().dispatchEvent(new Event('input', { bubbles: true }));
  });
  await pass(500);
}

beforeEach(async () => {
  vi.useFakeTimers();
  hold = null;
  // jsdom lays nothing out: everything has a box, all of it in sight.
  const box = new DOMRect(10, 10, 100, 20);
  const boxes = [box] as unknown as DOMRectList;
  vi.spyOn(Element.prototype, 'getClientRects').mockReturnValue(boxes);
  vi.spyOn(Element.prototype, 'getBoundingClientRect').mockReturnValue(box);
  Range.prototype.getBoundingClientRect = () => box;
  Range.prototype.getClientRects = () => boxes;
  document.elementFromPoint = () => null;
  root = createRoot(document.body.appendChild(document.createElement('div')));
  await act(() => root.render(<WindowFind><Conversation /></WindowFind>));
});

afterEach(async () => {
  await act(() => root.unmount());
  vi.restoreAllMocks();
  vi.useRealTimers();
});

describe('the count, with pages further back', () => {
  it('never leaves out the matches of a page as it’s laid out', async () => {
    await find('lamp');
    expect(count()).toBe('3 of 4');
    const said = countsSaid();
    await act(() => scrolledUp());
    expect(count()).toBe('3 of 4');
    await pass(500);
    expect(count()).toBe('3 of 4');
    expect(said.filter((c) => c !== '3 of 4')).toEqual([]);
  });

  // The conversation is asked again every 100 ms meanwhile, so when in those it lands matters.
  it.each([500, 520, 540, 560, 580])('goes to a match further back once its page is laid out, %i ms late', async (late) => {
    let lay: (() => void) | null = null;
    hold = (now) => (lay = now);
    await find('middle');
    expect(lay).not.toBeNull();
    // The window changes, and is read again, before the page is in it.
    await act(() => void document.body.appendChild(document.createElement('p')));
    await pass(late);
    hold = null;
    await act(() => lay!());
    await pass(500);
    expect(count()).toBe('1 of 1');
  });
});
