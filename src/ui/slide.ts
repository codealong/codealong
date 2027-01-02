// A conversation at its end goes on with what comes in as a scroll would: what's in view slides up
// by as far as the end went, rather than jump there. The view itself is at its end at once, which
// is what it follows by (SessionThread.tsx `follows`), so only what's drawn moves.

import { baseMs, moveBy, movesHere, stopped } from '../motion';

/** What of each view is sliding now. */
const sliding = new WeakMap<Element, Animation[]>();

/** Has what's sliding in `view` be where it's going, and says how far it still had to go. Before
 *  the view is measured: rows still below their places make what it scrolls that much taller, so
 *  one scrolled near its end part way through a slide would seem further from it than it is. */
export function cutSlide(view: Element): number {
  const runs = sliding.get(view);
  if (!runs) return 0;
  sliding.delete(view);
  const row = (runs.find((r) => r.playState === 'running')?.effect as KeyframeEffect | undefined)?.target;
  const left = row ? new DOMMatrixReadOnly(getComputedStyle(row).transform).m42 : 0;
  for (const run of runs) stopped(run);
  return left;
}

/** Where `view` was last put at its end (`endAt`), as its scroll is heard, while it hasn't moved from
 *  there: none once it has, when what was sliding rests, for it to be measured. */
export function stillAt(view: Element, endAt: number | null): number | null {
  if (endAt !== null && Math.abs(view.scrollTop - endAt) < 1) return endAt;
  cutSlide(view);
  return null;
}

/** Puts `view` at its end. With `slides`, what's in view slides up by as far as that went, on top
 *  of what was left of a slide under way, which goes on either way; what went further than you
 *  could follow is just there. `rested` is called once a slide is over. */
export function goToEnd(view: HTMLElement, slides: boolean, rested: () => void): void {
  const left = cutSlide(view);
  const was = view.scrollTop;
  view.scrollTop = view.scrollHeight;
  const from = left + (slides ? view.scrollTop - was : 0);
  if (from < 1 || from > view.clientHeight / 2 || !movesHere()) return;
  const { top, bottom } = view.getBoundingClientRect();
  // What floats over the view has no height of its own (.ca-thread-pin).
  const rows = [...view.children].filter((row) => {
    const r = row.getBoundingClientRect();
    return r.height > 0 && r.bottom > top - from && r.top < bottom;
  });
  const timing = { duration: baseMs(view), easing: 'ease-out' };
  const over = () => {
    if (sliding.get(view) === runs) sliding.delete(view);
    rested();
  };
  const runs = rows.map((row, i) => moveBy(row, [{ transform: `translateY(${from}px)` }, { transform: 'none' }], timing, i === rows.length - 1 ? over : undefined));
  sliding.set(view, runs);
}
