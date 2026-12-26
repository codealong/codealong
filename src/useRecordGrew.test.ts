// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, engine, mountHook } from './testing/dom';
import { PACE_MS, useRecordGrew } from './useRecordGrew';

describe('useRecordGrew', () => {
  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => void vi.useRealTimers());
  const grew = async (key: string) => {
    act(() => engine.emit('record-grew', { key }));
    await act(async () => void (await vi.advanceTimersByTimeAsync(0)));
  };
  const mount = async () => {
    const due: (() => void)[] = [];
    const read = vi.fn(() => new Promise<void>((r) => due.push(r)));
    const h = mountHook(() => useRecordGrew('claude:claude:kestrel', read));
    await act(async () => void (await vi.advanceTimersByTimeAsync(20)));
    return { read, due, unmount: h.unmount };
  };

  it('reads as its own session’s record grows, and what grew meanwhile once that read is in', async () => {
    const { read, due } = await mount();
    await grew('claude:claude:other');
    expect(read).not.toHaveBeenCalled();
    await grew('claude:claude:kestrel');
    expect(read).toHaveBeenCalledTimes(1);
    await grew('claude:claude:kestrel');
    await grew('claude:claude:kestrel');
    expect(read).toHaveBeenCalledTimes(1);
    due[0]();
    await act(async () => void (await vi.advanceTimersByTimeAsync(PACE_MS + 1)));
    expect(read).toHaveBeenCalledTimes(2);
    due[1]();
    await act(async () => void (await vi.advanceTimersByTimeAsync(PACE_MS * 3)));
    expect(read).toHaveBeenCalledTimes(2);
  });

  it('reads nothing in a window nobody sees, nor once it’s gone', async () => {
    const { read, unmount } = await mount();
    const hidden = vi.spyOn(document, 'hidden', 'get').mockReturnValue(true);
    await grew('claude:claude:kestrel');
    expect(read).not.toHaveBeenCalled();
    hidden.mockRestore();
    unmount();
    await grew('claude:claude:kestrel');
    expect(read).not.toHaveBeenCalled();
  });
});
