// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { act, mountHook } from './testing/dom';
import { SNOOZED_PINS, SNOOZED_PR_PINS, useSectionFolds } from './sectionFolds';

// Asked 2026-12-08: a snoozed pin took the room of one at work in Pinned.
describe('useSectionFolds snoozed pins', () => {
  it('keeps them out of sight at launch, and the chip, a search or a reveal lists them, with Pinned', () => {
    localStorage.clear();
    const folds = mountHook((searching: boolean) => useSectionFolds(searching), false);
    expect(folds.current.isFolded(SNOOZED_PINS)).toBe(true);
    expect(folds.current.isFolded(SNOOZED_PR_PINS)).toBe(true);
    expect(folds.current.isFolded('pinned')).toBe(false);

    // The chip lists them, and hides them again.
    act(() => folds.current.toggleFor(SNOOZED_PINS)?.());
    expect(folds.current.isFolded(SNOOZED_PINS)).toBe(false);
    act(() => folds.current.toggleFor(SNOOZED_PINS)?.());
    expect(folds.current.isFolded(SNOOZED_PINS)).toBe(true);

    // With Pinned folded, the chip opens Pinned on them, listed, whether or not they were.
    act(() => folds.current.toggle('pinned'));
    expect(folds.current.isFolded('pinned')).toBe(true);
    act(() => folds.current.toggleFor(SNOOZED_PINS)?.());
    expect([folds.current.isFolded('pinned'), folds.current.isFolded(SNOOZED_PINS)]).toEqual([false, false]);
    act(() => folds.current.toggle('pinned'));
    act(() => folds.current.toggleFor(SNOOZED_PINS)?.());
    expect([folds.current.isFolded('pinned'), folds.current.isFolded(SNOOZED_PINS)]).toEqual([false, false]);

    // A session shown from elsewhere opens them, and Pinned with them; unfolding twice keeps them open.
    act(() => folds.current.toggle(SNOOZED_PINS));
    act(() => folds.current.toggle('pinned'));
    act(() => folds.current.unfold(SNOOZED_PINS));
    act(() => folds.current.unfold(SNOOZED_PINS));
    expect([folds.current.isFolded('pinned'), folds.current.isFolded(SNOOZED_PINS)]).toEqual([false, false]);
    // The PRs view's open on their own.
    expect(folds.current.isFolded(SNOOZED_PR_PINS)).toBe(true);
    act(() => folds.current.unfold(SNOOZED_PR_PINS));
    expect(folds.current.isFolded(SNOOZED_PR_PINS)).toBe(false);

    // A search lists them, and their chip then has nothing to toggle.
    act(() => folds.current.toggle(SNOOZED_PINS));
    folds.rerender(true);
    expect(folds.current.isFolded(SNOOZED_PINS)).toBe(false);
    expect(folds.current.toggleFor(SNOOZED_PINS)).toBeUndefined();
    folds.rerender(false);
    expect(folds.current.isFolded(SNOOZED_PINS)).toBe(true);

    // The next launch starts them out of sight again, though Pinned's own fold is remembered.
    act(() => folds.current.toggle(SNOOZED_PINS));
    expect(folds.current.isFolded(SNOOZED_PINS)).toBe(false);
    act(() => folds.current.toggle('pinned'));
    folds.unmount();
    const next = mountHook(() => useSectionFolds(false));
    expect([next.current.isFolded('pinned'), next.current.isFolded(SNOOZED_PINS)]).toEqual([true, true]);
  });
});
