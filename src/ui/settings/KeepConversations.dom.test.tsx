// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createRoot } from 'react-dom/client';
import { act, engine } from '../../testing/dom';
import type { AccountPlan, Config } from '../../types';
import { KeepConversationsField, keepOptions, planWords } from './KeepConversations';

const plan = (p: Partial<AccountPlan>): AccountPlan => ({ account: 'codex', days: 30, how: 'asked', goes: 0, bytes: 0, stays: 0, problem: null, ...p });

describe('what a pick deletes', () => {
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
  type Ask = { days: number; daysFor: Record<string, number>; ask: { is: 'check' | 'plan' } | { is: 'save'; shown: Record<string, number> } };
  /** The server, with days you've agreed to for codex (retention.rs `to_show`). */
  const serve = (agreed: number | null, goes = plan({})) =>
    engine.answer('keep_conversations', (a: Record<string, unknown>) => {
      const { days, daysFor, ask } = a as unknown as Ask;
      const will = daysFor.codex ?? days;
      if (ask.is === 'plan') return { toShow: [], plan: [{ ...goes, days: will }, plan({ account: 'cursor', days: will, how: 'never' })] };
      const shown = ask.is === 'save' && ask.shown.codex === will;
      return { toShow: will > 0 && !shown && (agreed == null || will < agreed) ? ['codex'] : [], plan: [] };
    });
  const saves = () => engine.sent('keep_conversations').filter((a) => (a as unknown as Ask).ask.is === 'save');
  const dialog = () => document.querySelector('[role="dialog"]');
  const press = (label: string) =>
    act(async () => {
      [...document.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent?.trim() === label)!.click();
    });

  it('shows what goes and saves nothing until you say Delete', async () => {
    serve(null, plan({ goes: 12, bytes: 5_000_000 }));
    await show({ keep_conversations: 0 });
    await press('After 30 days');
    expect(dialog()?.textContent).toContain('12 conversations, 5.0 MB');
    expect(onReload).not.toHaveBeenCalled();
    await press('Delete old conversations');
    expect(saves().at(-1)).toEqual({ days: 30, daysFor: {}, ask: { is: 'save', shown: { codex: 30 } } });
    expect(onReload).toHaveBeenCalled();
    expect(dialog()).toBeNull();
  });

  it('shows the days the file has that you never agreed to, and agrees to them as they are', async () => {
    serve(null, plan({ goes: 12, bytes: 5_000_000 }));
    await show({ keep_conversations: 0, keep_conversations_for: { codex: 14 } });
    expect(document.querySelector('.ca-keep-waiting')?.textContent).toContain('The days config.toml has for codex wait for your OK');
    await press('Show what would go…');
    expect(dialog()?.textContent).toContain('12 conversations, 5.0 MB');
    expect(saves()).toHaveLength(0);
    await press('Delete old conversations');
    expect(saves()).toEqual([{ days: 0, daysFor: { codex: 14 }, ask: { is: 'save', shown: { codex: 14 } } }]);
  });

  it('says so when an account it didn’t show has come since', async () => {
    serve(null);
    await show({ keep_conversations: 0 });
    await press('After 30 days');
    engine.answer('keep_conversations', () => ({ toShow: ['codex-new'], plan: [] }));
    await press('Delete old conversations');
    expect(dialog()?.textContent).toContain('Nothing was saved: this doesn’t show codex-new.');
    expect(onReload).not.toHaveBeenCalled();
  });

  it('offers days of its own only to an account whose conversations go', async () => {
    serve(30);
    await show({ keep_conversations: 30 });
    await press('Set by account…');
    expect([...document.querySelectorAll('.ca-keep-accounts > div > span')].map((s) => s.textContent)).toEqual(['codex']);
  });

  it('turns off, or keeps longer, as picked', async () => {
    serve(30);
    await show({ keep_conversations: 30 });
    expect(document.querySelector('.ca-keep-waiting')).toBeNull();
    await press('Never');
    await press('After 90 days');
    expect(dialog()).toBeNull();
    expect(saves().map((a) => a.days)).toEqual([0, 90]);
    expect(onReload).toHaveBeenCalledTimes(2);
  });
});
