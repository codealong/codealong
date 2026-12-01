// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { act, engine, mountHook, settle } from '../testing/dom';
import { board, lane } from '../testing/fixtures';
import { useQuickImprove } from './useQuickImprove';

describe('useQuickImprove', () => {
  // The quick panel follows a source on another Mac there as soon as the dialog closes, before
  // the config is read: Set it up's session still starts here, as the panel stood at the click
  // (dev-setup-check.js "it starts in a chat of its own on this machine").
  it('starts Set it up with the panel’s start as of the click, not as of when the config is read', async () => {
    engine.window('quick');
    const chats = lane({ id: '/me/chats', path: '/me/chats', project: '', startsChats: true });
    let answerConfig: (view: unknown) => void = () => {};
    engine.answer('get_config', () => new Promise((resolve) => (answerConfig = resolve)));
    const atClick = vi.fn();
    const later = vi.fn();
    const startNow = { current: atClick };
    const h = mountHook(() =>
      useQuickImprove({
        board: board({ lanes: [chats], improve: { installed: true } }),
        devices: null,
        setLaneId: () => {},
        setDevice: () => {},
        setProject: () => {},
        setError: () => {},
        setInfo: () => {},
        refocus: () => {},
        startNow,
      }),
    );

    act(() => h.current.setUpDev(false));
    await settle();
    expect(engine.sent('get_config')).toHaveLength(1);
    // Meanwhile the panel has followed the source to another Mac, and its start is that Mac's.
    startNow.current = later;
    answerConfig({ config: { scan: ['/me/src'] } });
    await settle();

    expect(later).not.toHaveBeenCalled();
    expect(atClick).toHaveBeenCalledTimes(1);
    expect(atClick.mock.calls[0][0]).toMatchObject({ lane: chats, newWorktree: false });
    expect(atClick.mock.calls[0][0].prompt).toContain('Clone https://github.com/codealong/codealong into /me/src');
  });
});
