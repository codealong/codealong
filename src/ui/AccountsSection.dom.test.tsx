// @vitest-environment jsdom
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import type { AccountInfo, Config, Training } from '../types';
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

function renderAccounts(accounts: AccountInfo[], cfg: Config, onSaved = vi.fn(), training?: Training[]) {
  engine.answer('get_accounts', accounts);
  engine.answer('found_accounts', []);
  engine.answer('chrome_profiles', []);
  engine.answer('devices_state', { enabled: false, me: '', name: '', tailscale: false, iroh: false, remoteControl: false, inBar: true, online: false, devices: [] });
  engine.answer('open_account_settings', undefined);
  engine.answer('save_accounts', undefined);
  engine.answer('set_harness_effort', undefined);
  engine.answer('set_account_default', { defaults: accounts[0]?.defaults, savedTo: '~/.claude/settings.json' });
  engine.answer('set_privacy_level', undefined);

  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  act(() => {
    root.render(
      <AccountsSection
        focus={null}
        usage={[]}
        training={training}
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

  it('picks global privacy level, renders per-account check breakdowns, and fixes accounts in one click', async () => {
    const cfg = { accounts: [], harnesses: {}, privacy: { level: 'private' } } as unknown as Config;
    const training: Training[] = [
      {
        account: 'claude',
        state: 'off',
        note: 'Help improve Claude is off.',
        canStop: false,
        url: null,
        asOf: 1_700_000_000_000 - 60_000,
        level: 'private',
        boundary: 'work',
        checks: [
          { id: 'training', label: 'Model training', level: 'no-training', state: 'off', note: 'Help improve Claude is off.', canFix: false, local: false },
          { id: 'error-reporting', label: 'Error reporting', level: 'private', state: 'on', note: 'DISABLE_ERROR_REPORTING is unset in ~/.claude/settings.json.', canFix: true, local: true },
          { id: 'telemetry', label: 'Usage telemetry', level: 'no-telemetry', state: 'on', note: 'DISABLE_TELEMETRY is unset.', sideEffect: 'Also disables Claude Remote Control and live feature flags.', canFix: true, local: true },
        ],
      },
    ];
    const fixed: Training = {
      ...training[0],
      checks: training[0].checks!.map((c) => (c.id === 'error-reporting' ? { ...c, state: 'off', note: 'DISABLE_ERROR_REPORTING=1.' } : c)),
    };
    engine.answer('fix_privacy', fixed);

    const { host, onSaved } = renderAccounts([acct({ name: 'claude', harness: 'claude' })], cfg, vi.fn(), training);
    await settle();

    // Global card shows bulk fix for the failing account and changes level via set_privacy_level.
    const privacyCard = host.querySelector('.ca-privacy-card')!;
    expect(privacyCard.textContent).toContain('1 account falls short');
    const noTelemetryBtn = Array.from(privacyCard.querySelectorAll('button')).find((b) => b.textContent?.trim() === 'No telemetry')!;
    act(() => noTelemetryBtn.click());
    await settle();
    expect(engine.sent('set_privacy_level')).toEqual([{ level: 'no-telemetry' }]);
    expect(onSaved).toHaveBeenCalledTimes(1);

    // Account card shows boundary override, required checks, and optional telemetry tradeoff.
    const cardText = host.querySelector('#ca-acct-claude')?.textContent ?? '';
    expect(cardText).toContain('Level: Private (from work boundary)');
    expect(cardText).toContain('Error reporting:');
    expect(cardText).toContain('Usage telemetry (optional): Also disables Claude Remote Control');
    expect(cardText).toContain('1 privacy issue');

    // Bulk Fix button fixes the account via fix_privacy.
    const bulkBtn = Array.from(privacyCard.querySelectorAll('button')).find((b) => b.textContent?.trim() === 'Fix 1 account')!;
    act(() => bulkBtn.click());
    await settle();
    expect(engine.sent('fix_privacy')).toEqual([{ name: 'claude' }]);
    expect(privacyCard.querySelector('.ca-privacy-status')?.textContent).toContain('Applied privacy settings to 1 account');
  });

  it('displays default mode and model on account cards and saves native mode/model edits via set_account_default', async () => {
    const cfg = { accounts: [], harnesses: {} } as unknown as Config;
    const claudeDefaults = {
      account: 'claude',
      mode: 'auto',
      modeSkips: false,
      modes: [
        { id: 'default', kind: 'asks' as const, label: 'Manual', detail: 'Asks first' },
        { id: 'auto', kind: 'auto' as const, label: 'Auto', detail: 'Classifier' },
        { id: 'bypassPermissions', kind: 'skips' as const, label: 'Bypass', detail: 'Does everything without asking' },
      ],
      modeSource: '~/.claude/settings.json',
      secondaryMode: null,
      model: 'opus[1m]',
      modelLabel: 'Opus 5.6 (1M context)',
      models: [
        { id: 'opus[1m]', label: 'Opus 5.6 (1M context)' },
        { id: 'sonnet', label: 'Sonnet 5.6' },
      ],
      modelSource: '~/.claude/settings.json',
      effort: null,
      harnessEffort: null,
      nativeEffort: 'xhigh',
      start: 'codealong' as const,
      startPlaces: ['codealong' as const, 'terminal' as const],
      settingsPath: '~/.claude/settings.json',
    };
    const cursorDefaults = {
      account: 'cursor',
      mode: 'auto-review',
      modeSkips: false,
      modes: [{ id: 'auto-review', kind: 'auto' as const, label: 'Auto-review', detail: 'Reviewer' }],
      modeSource: '~/.cursor/cli-config.json',
      secondaryMode: { surface: 'Cursor app', kind: 'skips' as const, label: 'Run Everything', hint: 'edit in Cursor' },
      model: 'composer-2',
      modelLabel: 'Composer 2',
      models: [{ id: 'composer-2', label: 'Composer 2' }],
      modelSource: '~/.cursor/cli-config.json',
      effort: null,
      harnessEffort: null,
      nativeEffort: null,
      start: 'terminal' as const,
      startPlaces: ['terminal' as const, 'background' as const],
      settingsPath: '~/.cursor/cli-config.json',
    };
    const { host } = renderAccounts(
      [
        acct({ name: 'claude', harness: 'claude', defaults: claudeDefaults }),
        acct({ name: 'cursor', harness: 'cursor', home: '~/.cursor', defaults: cursorDefaults }),
      ],
      cfg,
    );
    await settle();

    const claudeCard = host.querySelector('#ca-acct-claude')!;
    expect(claudeCard.textContent).toContain('Default mode');
    expect(claudeCard.textContent).toContain('Auto');
    expect(claudeCard.textContent).toContain('~/.claude/settings.json');
    expect(claudeCard.textContent).toContain('Opus 5.6 (1M)');

    const cursorCard = host.querySelector('#ca-acct-cursor')!;
    expect(cursorCard.textContent).toContain('Auto-review');
    expect(cursorCard.textContent).toContain('Cursor app:');
    expect(cursorCard.textContent).toContain('Run Everything');

    // Edit claude's mode and model, then submit.
    const editBtn = Array.from(claudeCard.querySelectorAll('button')).find((b) => b.textContent?.trim() === 'Edit') as HTMLButtonElement;
    act(() => editBtn.click());
    await settle();
    const bypassBtn = Array.from(host.querySelectorAll('.ca-acct-form .ca-modeseg button')).find((b) => b.textContent?.trim() === 'Bypass') as HTMLButtonElement;
    act(() => bypassBtn.click());
    const select = host.querySelector<HTMLSelectElement>('#ca-acct-model')!;
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value')!.set!.call(select, 'sonnet');
      select.dispatchEvent(new Event('change', { bubbles: true }));
    });
    act(() => void host.querySelector('.ca-acct-form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })));
    await settle();
    expect(engine.sent('set_account_default')).toEqual([
      { account: 'claude', change: { field: 'mode', value: 'bypassPermissions' } },
      { account: 'claude', change: { field: 'model', value: 'sonnet' } },
    ]);
  });

  it('does not overwrite mode or model when defaults change externally while Edit is open', async () => {
    const cfg = { accounts: [], harnesses: {} } as unknown as Config;
    const initialDefaults = {
      account: 'claude',
      mode: 'bypassPermissions',
      modeSkips: true,
      modes: [
        { id: 'auto', kind: 'auto' as const, label: 'Auto', detail: 'Classifier' },
        { id: 'bypassPermissions', kind: 'skips' as const, label: 'Bypass', detail: 'Skips approvals' },
      ],
      modeSource: '~/.claude/settings.json',
      secondaryMode: null,
      model: 'opus[1m]',
      modelLabel: 'Opus 5.6 (1M context)',
      models: [
        { id: 'opus[1m]', label: 'Opus 5.6 (1M context)' },
        { id: 'sonnet', label: 'Sonnet 5.6' },
      ],
      modelSource: '~/.claude/settings.json',
      effort: null,
      harnessEffort: null,
      nativeEffort: 'xhigh',
      start: 'codealong' as const,
      startPlaces: ['codealong' as const, 'terminal' as const],
      settingsPath: '~/.claude/settings.json',
    };
    const accountsList = [acct({ name: 'claude', harness: 'claude', defaults: initialDefaults })];
    engine.answer('get_accounts', accountsList);
    engine.answer('found_accounts', []);
    engine.answer('chrome_profiles', []);
    engine.answer('devices_state', { enabled: false, me: '', name: '', tailscale: false, iroh: false, remoteControl: false, inBar: true, online: false, devices: [] });
    engine.answer('save_accounts', undefined);
    engine.answer('set_account_default', { defaults: initialDefaults, savedTo: '~/.claude/settings.json' });
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    unmount = () => {
      act(() => root.unmount());
      host.remove();
    };
    act(() => root.render(<AccountsSection focus={null} usage={[]} accountDefaults={[initialDefaults]} terminal="Ghostty" cfg={cfg} now={0} onSaved={() => {}} />));
    await settle();

    // Open Edit while mode is Bypass and model is Opus.
    const editBtn = Array.from(host.querySelectorAll('#ca-acct-claude button')).find((b) => b.textContent?.trim() === 'Edit') as HTMLButtonElement;
    act(() => editBtn.click());
    await settle();

    // Meanwhile, mode and model change externally (hover card or native config).
    const externalDefaults = { ...initialDefaults, mode: 'auto', modeSkips: false, model: 'sonnet', modelLabel: 'Sonnet 5.6' };
    act(() => root.render(<AccountsSection focus={null} usage={[]} accountDefaults={[externalDefaults]} terminal="Ghostty" cfg={cfg} now={0} onSaved={() => {}} />));

    // User changes only Usage cap and clicks Save: untouched mode/model must NOT be written back.
    const capInput = host.querySelector<HTMLInputElement>('input[aria-label="Usage cap percentage"]')!;
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(capInput, '80');
      capInput.dispatchEvent(new Event('input', { bubbles: true }));
    });
    act(() => void host.querySelector('.ca-acct-form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })));
    await settle();
    expect(engine.sent('set_account_default')).toEqual([]);
  });
});
