// @vitest-environment jsdom
import { engine, mountHook, settle } from './testing/dom';
import { describe, expect, it } from 'vitest';
import { useFullScreen } from './glass';

describe('useFullScreen', () => {
  it('follows the window into full screen and out', async () => {
    engine.answer('plugin:window|is_fullscreen', false);
    const hook = mountHook(() => useFullScreen());
    await settle();
    expect(hook.current).toBe(false);
    engine.emitTo('main', 'full-screen', true);
    await settle();
    expect(hook.current).toBe(true);
    expect(document.documentElement.classList.contains('is-fullscreen')).toBe(true);
    engine.emitTo('main', 'full-screen', false);
    await settle();
    expect(hook.current).toBe(false);
    expect(document.documentElement.classList.contains('is-fullscreen')).toBe(false);
  });

  it('misses no going into full screen while its listener is being put in', async () => {
    engine.answer('plugin:window|is_fullscreen', false);
    const release = engine.holdListening();
    const hook = mountHook(() => useFullScreen());
    await settle();
    // The window goes into full screen before the page listens: the event doesn't reach it.
    engine.answer('plugin:window|is_fullscreen', true);
    engine.emitTo('main', 'full-screen', true);
    release();
    await settle();
    expect(hook.current).toBe(true);
    expect(document.documentElement.classList.contains('is-fullscreen')).toBe(true);
  });

  it('knows a page loaded in full screen is in it', async () => {
    engine.answer('plugin:window|is_fullscreen', true);
    const hook = mountHook(() => useFullScreen());
    await settle();
    expect(hook.current).toBe(true);
  });
});
