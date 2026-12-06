// @vitest-environment jsdom
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import type { AccountInfo, Config } from '../types';
import { accountEffortWords, AccountsSection } from './AccountsSection';

let unmount: (() => void) | null = null;
afterEach(() => {
  unmount?.();
  unmount = null;
});

function acct(over: Partial<AccountInfo> = {}): AccountInfo {
  return {
    name: 'claude',
    harness: 'claude',
    home: '~/.claude',
    command: 'claude',
    start: 'codealong',
    acp: null,
    monthly: null,
    per_token: false,
    usage_cap: null,
    disabled: false,
    chrome_profile: null,
    effort: null,
    nativeEffort: 'xhigh',
    settingsPath: '~/.claude/settings.json',
    makesPages: true,
    copiesSettings: true,
    folderExists: true,
    signedIn: true,
    email: 'sam@home.example',
    signInNote: null,
    missingCli: null,
    ...over,
  };
}

function renderAccounts(accounts: AccountInfo[], cfg: Config, onSaved = vi.fn()) {
  engine.answer('get_accounts', accounts);
  engine.answer('found_accounts', []);
  engine.answer('chrome_profiles', []);
  engine.answer('devices_state', { enabled: false, me: '', name: '', tailscale: false, iroh: false, remoteControl: false, inBar: true, online: false, devices: [] });
  engine.answer('open_account_settings', undefined);
  engine.answer('save_accounts', undefined);
  engine.answer('set_harness_effort', undefined);

  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  act(() => {
    root.render(
      <AccountsSection
        focus={null}
        usage={[]}
        terminal="Ghostty"
        editor="Zed"
        cfg={cfg}
        cfgDisabled={false}
        now={1_700_000_000_000}
        onSaved={onSaved}
      />,
    );
  });
  unmount = () => {
    act(() => root.unmount());
    host.remove();
  };
  return { host, onSaved };
}

describe('Settings › Accounts default effort and Open settings', () => {
  it('explains where each account’s resolved default effort comes from', () => {
    expect(accountEffortWords({ harness: 'claude', effort: 'max', nativeEffort: 'xhigh' }, 'high')).toBe('Max (account override)');
    expect(accountEffortWords({ harness: 'claude', effort: null, nativeEffort: 'xhigh' }, 'high')).toBe('High (Claude Code default)');
    expect(accountEffortWords({ harness: 'claude', effort: null, nativeEffort: 'xhigh' }, null)).toBe('Extra (account’s own)');
    expect(accountEffortWords({ harness: 'claude', effort: null, nativeEffort: null }, null)).toBe('Account’s own');
    expect(accountEffortWords({ harness: 'cursor', effort: null, nativeEffort: null }, null)).toBeNull();
  });

  it('saves per-harness default effort and shows resolved effort on each account card', async () => {
    const cfg = { accounts: [], harnesses: { claude: { effort: 'high' } } } as unknown as Config;
    const { host, onSaved } = renderAccounts(
      [
        acct({ name: 'claude', harness: 'claude', effort: null, nativeEffort: 'xhigh' }),
        acct({ name: 'claude-work', harness: 'claude', home: '~/.claude-work', effort: 'max', nativeEffort: 'xhigh', settingsPath: '~/.claude-work/settings.json' }),
        acct({ name: 'codex', harness: 'codex', home: '~/.codex', effort: null, nativeEffort: 'high', settingsPath: '~/.codex/config.toml' }),
        acct({ name: 'cursor', harness: 'cursor', home: '~/.cursor', effort: null, nativeEffort: null, settingsPath: '~/.cursor/cli-config.json' }),
      ],
      cfg,
    );
    await settle();

    // Account cards show resolved default effort (and omit it for Cursor).
    expect(host.querySelector('#ca-acct-claude')?.textContent).toContain('High (Claude Code default)');
    expect(host.querySelector('#ca-acct-claude-work')?.textContent).toContain('Max (account override)');
    expect(host.querySelector('#ca-acct-codex')?.textContent).toContain('High (account’s own)');
    expect(host.querySelector('#ca-acct-cursor')?.textContent).not.toContain('Default effort');

    // Picking a per-harness default effort sends set_harness_effort (not save_config).
    const codexRow = Array.from(host.querySelectorAll('.ca-effort-row')).find((r) => r.textContent?.includes('Codex'))!;
    const xhighBtn = Array.from(codexRow.querySelectorAll('button')).find((b) => b.textContent === 'Extra high')!;
    act(() => xhighBtn.click());
    await settle();
    expect(engine.sent('set_harness_effort')).toEqual([{ harness: 'codex', effort: 'xhigh' }]);
    expect(engine.sent('save_config')).toEqual([]);
    expect(onSaved).toHaveBeenCalledTimes(1);

    // Picking Account's own clears the harness default.
    const claudeRow = Array.from(host.querySelectorAll('.ca-effort-row')).find((r) => r.textContent?.includes('Claude Code'))!;
    const ownBtn = Array.from(claudeRow.querySelectorAll('button')).find((b) => b.textContent === 'Account’s own')!;
    act(() => ownBtn.click());
    await settle();
    expect(engine.sent('set_harness_effort')).toEqual([
      { harness: 'codex', effort: 'xhigh' },
      { harness: 'claude', effort: null },
    ]);
    expect(onSaved).toHaveBeenCalledTimes(2);
  });

  it('edits per-account effort override and opens harness settings from each account card', async () => {
    const cfg = { accounts: [], harnesses: { claude: { effort: 'high' } } } as unknown as Config;
    const { host } = renderAccounts([acct({ name: 'claude', harness: 'claude', effort: null, nativeEffort: 'xhigh', settingsPath: '~/.claude/settings.json' })], cfg);
    await settle();

    // Open settings button has a helpful tooltip and invokes open_account_settings.
    const openBtn = Array.from(host.querySelectorAll('#ca-acct-claude .ca-acct-actions button')).find((b) => b.textContent?.trim() === 'Open settings') as HTMLButtonElement;
    expect(openBtn).toBeTruthy();
    expect(openBtn.title).toBe('Open ~/.claude/settings.json in Zed');
    act(() => openBtn.click());
    await settle();
    expect(engine.sent('open_account_settings')).toEqual([{ account: 'claude' }]);

    // Edit form shows Default (High) inheriting the harness default, and saving persists an override.
    const editBtn = Array.from(host.querySelectorAll('#ca-acct-claude .ca-acct-actions button')).find((b) => b.textContent?.trim() === 'Edit') as HTMLButtonElement;
    act(() => editBtn.click());
    await settle();
    const formButtons = Array.from(host.querySelectorAll('.ca-acct-form button')).map((b) => b.textContent?.trim());
    expect(formButtons).toContain('Default (High)');
    const maxBtn = Array.from(host.querySelectorAll('.ca-acct-form button')).find((b) => b.textContent?.trim() === 'Max') as HTMLButtonElement;
    act(() => maxBtn.click());
    act(() => void host.querySelector('.ca-acct-form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })));
    await settle();
    const saved = engine.sent('save_accounts') as Array<{ accounts: Array<{ name: string; effort: string | null }> }>;
    expect(saved[0].accounts[0].effort).toBe('max');
  });
});
