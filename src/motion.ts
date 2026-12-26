// Whether what a window moves can move: not where you've asked for less motion, in a window nobody
// sees, or on a test's page, whose elements can't.

const lessAsked = () => !!window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
/** Whether the page can have the window system move an element: a test's page can't. */
const canRun = () => typeof Element.prototype.animate === 'function';

export const movesHere = (): boolean => canRun() && !document.hidden && !lessAsked();

/** A CSS time in milliseconds: the build writes `180ms` as `.18s`. None where it isn't one. */
export function msOf(time: string): number | null {
  const m = /^\s*([\d.]+)(ms|s)\s*$/.exec(time);
  return m ? Number(m[1]) * (m[2] === 's' ? 1000 : 1) : null;
}

/** How long a row takes to its new place, a popover to open: `--dur-base` (design/tokens.json). */
export const baseMs = (el: Element): number => msOf(getComputedStyle(el).getPropertyValue('--dur-base')) ?? 180;
