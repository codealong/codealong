// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { mountHook } from '../testing/dom';
import { botViewOf, showBotConversation, showBotSession } from '../botConversation';
import * as fx from '../testing/fixtures';
import type { BotItem } from '../types';
import type { FindAsk } from './ThreadFind';
import { useBotPanel } from './BotConversation';

// A bot's session's panel (BotConversation.tsx `useBotPanel`): what a search found its session by
// opens its record on those words, from its conversation or with the record open on others.

const s = fx.session({ key: 'claude:claude:sec', bot: { id: 'b-sec', slug: 'security', name: 'Security', n: 3, current: true, paused: false } });
const bot = { id: 'b-sec', name: 'Security', n: 3, past: [] } as unknown as BotItem;

describe('a bot’s session’s panel', () => {
  it('opens its record on what a search found it by, from its conversation and from the record', () => {
    const panel = mountHook((find: FindAsk | null) => useBotPanel(s, bot, 0, find), null as FindAsk | null);
    expect(panel.current.record).toBe(false);
    panel.rerender({ words: 'rate limit', n: 1 });
    expect(botViewOf(s.key)).toEqual({ session: true, find: { words: 'rate limit', n: 1 } });
    expect(panel.current.record).toBe(true);
    expect(panel.current.find).toEqual({ words: 'rate limit', n: 1 });
    // Open on a turn's words, then another hit: the hit's words.
    showBotSession(s.key, 'One: the signing key');
    panel.rerender({ words: 'lockfile', n: 2 });
    expect(panel.current.find).toEqual({ words: 'lockfile', n: 2 });
    // Back to the conversation, the same hit doesn't open it again.
    showBotConversation(s.key);
    panel.rerender({ words: 'lockfile', n: 2 });
    expect(panel.current.record).toBe(false);
    panel.unmount();
  });

  it('is any other session’s record, with what a search found it by', () => {
    const other = fx.session({ key: 'claude:claude:plain' });
    const panel = mountHook(() => useBotPanel(other, undefined, 0, { words: 'x', n: 1 }));
    expect(panel.current).toEqual({ shown: null, record: true, find: { words: 'x', n: 1 } });
    expect(botViewOf(other.key).session).toBe(false);
    panel.unmount();
  });
});
