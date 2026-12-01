// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { act, engine, mountHook, settle } from '../testing/dom';
import { lane } from '../testing/fixtures';
import { useQuickListen } from './useQuickListen';

const ignore = () => {};

describe('useQuickListen', () => {
  // The quick panel works out its worktree after this hook has run, so the worktree comes in as
  // the row is drawn and as ⏎ is pressed; one kept from an earlier render was a pick behind
  // (quick-listen-check.js "a worktree picked is where its session starts").
  it('says and starts in the worktree it’s handed, and as a chat of its own without one', async () => {
    engine.window('quick');
    const tree = lane({ id: '/me/northwind/kestrel', callsign: 'kestrel' });
    const chats = lane({ id: '/me/chats', startsChats: true });
    const h = mountHook(() => useQuickListen(true, 1, 'Standup'));

    expect(h.current.listenRowAt(tree).why).toContain('a session started in kestrel');
    expect(h.current.listenRowAt(chats).why).toContain('a session started as a chat of its own');
    expect(h.current.listenRowAt(null).why).toContain('a session started as a chat of its own');

    const listen = (at: typeof tree | null) =>
      act(() =>
        h.current.listenToIt({
          lane: at,
          hearingHere: null,
          addingNow: null,
          attached: [],
          project: 'northwind',
          laneId: at?.id ?? null,
          device: null,
          opener: null,
          fullPromptNow: { current: '' },
          todoIdsNow: { current: [] },
          improveNow: { current: null },
          clearPrompt: ignore,
          setError: ignore,
          setInfo: ignore,
          setActiveKey: ignore,
          setDraft: ignore,
          setAsChat: ignore,
          setImprove: ignore,
          setTodoIds: ignore,
          setSendTo: ignore,
          setRecall: ignore,
          setProject: ignore,
          setLaneId: ignore,
          setDevice: ignore,
          setText: ignore,
          setAttached: ignore,
          reopen: ignore,
        }),
      );
    listen(tree);
    listen(chats);
    await settle();
    expect(engine.sent('listen_now').map((a) => a.lane)).toEqual([tree.id, null]);
  });
});
