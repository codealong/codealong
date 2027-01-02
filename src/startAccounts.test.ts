// @vitest-environment jsdom
import { beforeEach, describe, expect, it } from 'vitest';
import { startMade } from './startsMade';
import { act, engine, mountHook, settle } from './testing/dom';
import * as fx from './testing/fixtures';
import type { StartOptions } from './types';
import { useAutoPicks, useStartGroups } from './startAccounts';

// What the forms that offer Auto and the routing groups are told of whom each would start
// (`start_options`), as the engine's answer changes while they're up.

const first = (account: string) => ({ account, reason: 'first' as const, resetsAt: null });
const answer = (account: string): StartOptions => ({
  accounts: [fx.startAccount({ name: 'claude' }), fx.startAccount({ name: 'claude2' })],
  codexProjects: [],
  claudeModels: [],
  groups: [{ name: 'turns', strategy: 'round-robin', members: [], picks: [first(account)] }],
  autoPicks: [first(account)],
});

beforeEach(() => void engine.answer('start_options', () => answer('claude')));

describe('whom Auto and the groups would start, as the forms have it', () => {
  // The review of #1450: Auto's line followed a start, and the groups' beside it stayed as they opened.
  it('reads both again as a session is started, when a group that takes turns moves on', async () => {
    const w = mountHook(() => ({ auto: useAutoPicks(null), groups: useStartGroups() }), {});
    await settle();
    const now = () => [w.current.auto[0]?.account, w.current.groups[0]?.picks?.[0]?.account];
    expect(now()).toEqual(['claude', 'claude']);
    engine.answer('start_options', () => answer('claude2'));
    act(() => startMade());
    await settle();
    expect(now()).toEqual(['claude2', 'claude2']);
  });
});
