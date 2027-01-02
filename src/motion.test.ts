import { describe, expect, it, vi } from 'vitest';
import { moveBy, stopped } from './motion';

const code = import.meta.glob<string>(['./**/*.{ts,tsx}', '!./**/*.test.{ts,tsx}', '!./testing/**'], { query: '?raw', import: 'default', eager: true });

/** An element whose animations end when they're told to. */
function still() {
  const run = { onfinish: null as (() => void) | null, timeline: {} as object | null, cancelled: false, cancel: () => void (run.cancelled = true) };
  return { el: { animate: () => run } as unknown as Element, run, of: run as unknown as Animation };
}
const FRAMES = [{ opacity: 0 }, { opacity: 1 }];

describe('moveBy', () => {
  it('lets go of an animation once it is over, as WebKit never does', () => {
    const { el, run } = still();
    const over = vi.fn();
    moveBy(el, FRAMES, { duration: 180 }, over);
    run.onfinish!();
    expect(over).toHaveBeenCalledTimes(1);
    expect([run.onfinish, run.timeline]).toEqual([null, null]);
  });

  it('lets go of one that is stopped, and never says that one is over', () => {
    const { el, run, of } = still();
    const over = vi.fn();
    moveBy(el, FRAMES, { duration: 180 }, over);
    stopped(of);
    expect([run.cancelled, run.onfinish, run.timeline]).toEqual([true, null, null]);
    expect(over).not.toHaveBeenCalled();
  });

  it('leaves one that holds its last frame where it is until it is stopped', () => {
    const { el, run, of } = still();
    moveBy(el, FRAMES, { duration: 180, fill: 'forwards' });
    run.onfinish!();
    expect(run.timeline).not.toBeNull();
    stopped(of);
    expect([run.onfinish, run.timeline]).toEqual([null, null]);
  });

  it('is what starts every animation a window runs from a script', () => {
    const starts = Object.entries(code).filter(([, text]) => /\.animate\(/.test(text));
    expect(starts.map(([file]) => file)).toEqual(['./motion.ts']);
  });
});
