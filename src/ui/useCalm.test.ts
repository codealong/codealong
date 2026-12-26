// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, mountHook } from '../testing/dom';
import { CALM_MS, useCalm } from './useCalm';

describe('useCalm', () => {
  beforeEach(() => void vi.useFakeTimers({ now: 1_790_200_000_000 }));
  afterEach(() => void vi.useRealTimers());

  it('shows the latest words once the ones before have had their time', () => {
    const h = mountHook((p: { words: string; of: string }) => useCalm(p.words, p.of), { words: 'Read a', of: 'working' });
    act(() => vi.advanceTimersByTime(CALM_MS));
    h.rerender({ words: 'Read b', of: 'working' });
    expect(h.current).toBe('Read b');
    for (const words of ['Read c', 'Edit d']) {
      act(() => vi.advanceTimersByTime(300));
      h.rerender({ words, of: 'working' });
      expect(h.current).toBe('Read b');
    }
    act(() => vi.advanceTimersByTime(CALM_MS));
    expect(h.current).toBe('Edit d');
  });

  it('shows words that say another thing at once', () => {
    const h = mountHook((p: { words: string; of: string }) => useCalm(p.words, p.of), { words: 'Read a', of: 'working' });
    h.rerender({ words: 'Asks you', of: 'needs' });
    expect(h.current).toBe('Asks you');
  });
});
