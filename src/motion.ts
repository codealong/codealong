// Whether what a window moves can move: not where you've asked for less motion, in a window nobody
// sees, or on a test's page, whose elements can't.

const lessAsked = () => !!window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
/** Whether the page can have the window system move an element: a test's page can't. */
const canRun = () => typeof Element.prototype.animate === 'function';

export const movesHere = (): boolean => canRun() && !document.hidden && !lessAsked();

/** How long a row takes to its new place, a popover to open: `--dur-base` (design/tokens.json). */
export function baseMs(el: Element): number {
  return parseFloat(getComputedStyle(el).getPropertyValue('--dur-base')) || 180;
}
