// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createRoot } from 'react-dom/client';
import { act, engine } from '../../testing/dom';
import type { AccountPlan, Config } from '../../types';
import { deletesMore, KeepConversationsField, keepOptions, planWords } from './KeepConversations';

const plan = (p: Partial<AccountPlan>): AccountPlan => ({ account: 'codex', days: 30, how: 'asked', goes: 0, bytes: 0, stays: 0, problem: null, ...p });

describe('what a pick deletes', () => {
  it('is asked about only where an account keeps less than it did', () => {
    const accounts = ['claude', 'codex'];
    const none = { days: 0, own: {} };
    expect(deletesMore(none, { days: 30, own: {} }, accounts)).toBe(true);
    expect(deletesMore({ days: 30, own: {} }, { days: 90, own: {} }, accounts)).toBe(false);
    expect(deletesMore({ days: 30, own: {} }, none, accounts)).toBe(false);
    expect(deletesMore({ days: 90, own: {} }, { days: 90, own: { codex: 14 } }, accounts)).toBe(true);
    // An account back on everyone's days, which are shorter than its own were.
    expect(deletesMore({ days: 30, own: { codex: 0 } }, { days: 30, own: {} }, accounts)).toBe(true);
  });

  it('says what goes and what stays', () => {
    expect(planWords(plan({ goes: 5060, bytes: 2_010_000_000, stays: 3 }))).toBe('5,060 conversations, 2.0 GB; 3 in use or pinned stay');
    expect(planWords(plan({ goes: 1, bytes: 2000 }))).toBe('1 conversation, 2.0 KB');
    expect(planWords(plan({}))).toBe('Nothing that old now');
  });

  it('offers the file’s own days among the usual ones', () => {
    expect(keepOptions(45).map((o) => o.id)).toEqual([0, 14, 30, 45, 90, 365]);
    expect(keepOptions(30)).toHaveLength(5);
  });
});

describe('Delete old conversations', () => {
  let done: (() => void) | null = null;
  const onReload = vi.fn();
  beforeEach(() => onReload.mockClear());
  afterEach(() => {
    done?.();
    done = null;
  });
  const show = async (sessions: Partial<Config['sessions']>) => {
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    done = () => {
      act(() => root.unmount());
      host.remove();
    };
    const cfg = { accounts: [{ name: 'codex', harness: 'codex', home: '~/.codex' }, { name: 'cursor', harness: 'cursor', home: '~/.cursor' }], sessions } as unknown as Config;
    await act(async () => root.render(<KeepConversationsField cfg={cfg} disabled={false} onReload={onReload} />));
  };
  const saved = () => engine.sent('keep_conversations').filter((a) => !a.dryRun);
  const press = (label: string) =>
    act(async () => {
      [...document.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent?.trim() === label)!.click();
    });

  it('shows what goes and saves nothing until you say Delete', async () => {
    engine.answer('keep_conversations', (a: { dryRun: boolean }) => (a.dryRun ? [plan({ goes: 12, bytes: 5_000_000 })] : []));
    await show({ keep_conversations: 0 });
    await press('After 30 days');
    expect(document.querySelector('[role="dialog"]')?.textContent).toContain('12 conversations, 5.0 MB');
    expect(saved()).toHaveLength(0);
    await press('Delete old conversations');
    expect(saved()).toEqual([{ days: 30, daysFor: {}, dryRun: false }]);
    expect(onReload).toHaveBeenCalled();
  });

  it('offers days of its own only to an account whose conversations go', async () => {
    await show({ keep_conversations: 30 });
    await press('Set by account…');
    expect([...document.querySelectorAll('.ca-keep-accounts > div > span')].map((s) => s.textContent)).toEqual(['codex']);
  });

  it('turns off, or keeps longer, as picked', async () => {
    engine.answer('keep_conversations', () => []);
    await show({ keep_conversations: 30 });
    await press('Never');
    expect(document.querySelector('[role="dialog"]')).toBeNull();
    expect(engine.sent('keep_conversations')).toEqual([{ days: 0, daysFor: {}, dryRun: false }]);
  });
});
