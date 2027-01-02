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

/** Moves `el` through `frames`, and says when it's over, unless it's stopped first (`stopped`).
 *  Every animation a window starts from a script goes through here, to be let go of afterwards:
 *  WebKit keeps each one it has made for as long as the page lives, finished or cancelled, with its
 *  `onfinish` and all that refers to, and a slide's had the conversation as it was drawn then. The
 *  main window held 3,000 of them after 50 minutes, through a collection it was asked for
 *  (2027-01-01). In a page of its own, of 300 elements a handler named all stayed, and none of them
 *  nor of the animations once its handler and its timeline were cleared. One that holds its last
 *  frame (`fill`) is over only when it's stopped. */
export function moveBy(el: Element, frames: Keyframe[], timing: KeyframeAnimationOptions, over?: () => void): Animation {
  const run = el.animate(frames, timing);
  run.onfinish = () => {
    if (!timing.fill) letGo(run);
    over?.();
  };
  return run;
}

/** Stops what `moveBy` started, under way or over. */
export function stopped(run: Animation): void {
  run.cancel();
  letGo(run);
}

function letGo(run: Animation): void {
  run.onfinish = null;
  run.timeline = null;
}
