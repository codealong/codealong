// @vitest-environment jsdom
import '../testing/dom';
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it, vi } from 'vitest';
import * as fx from '../testing/fixtures';
import type { AccountDefaultChange, AccountDefaultSaved, AccountDefaults, CliVersion, Resets, Training, Usage } from '../types';
import { StatusBar } from './StatusBar';

const NOW = 1_750_000_000_000;
let cleanup: (() => void) | null = null;
const realResizeObserver = globalThis.ResizeObserver;

afterEach(() => {
  cleanup?.();
  cleanup = null;
  globalThis.ResizeObserver = realResizeObserver;
  vi.useRealTimers();
});

function mountBar(usage: Usage[], training?: Training[], versions: { list?: CliVersion[]; onUpdate?: (account: string, harness: string) => void; onFixPrivacy?: (account: string) => void } = {}) {
  if (typeof globalThis.ResizeObserver === 'undefined') {
    globalThis.ResizeObserver = class {
      observe() {}
      unobserve() {}
      disconnect() {}
    } as unknown as typeof ResizeObserver;
  }
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  cleanup = () => {
    act(() => root.unmount());
    host.remove();
  };
  act(() => {
    root.render(
      <StatusBar
        usage={usage}
        now={NOW}
        training={training}
        onFixPrivacy={versions.onFixPrivacy}
        cliVersions={versions.list}
        onUpdateCli={versions.onUpdate}
        onQuick={() => {}}
        onAnalytics={() => {}}
        onSignIn={() => {}}
      />,
    );
  });
  return host;
}

describe('StatusBar account email', () => {
  it('shows the associated email in the hover popover when present, and omits it when absent', () => {
    vi.useFakeTimers();
    const claude = fx.usage({
      account: 'claude',
      plan: 'Max 20x',
      asOf: NOW - 60_000,
      meters: [fx.meter({ key: '5h', label: '5h', percent: 42 }), fx.meter({ key: 'week', label: 'Week', percent: 63 })],
      signedInAs: { email: 'sam@home.example' },
    });
    const cursor = fx.usage({
      account: 'cursor',
      harness: 'cursor',
      plan: 'Pro',
      asOf: NOW - 60_000,
      meters: [fx.meter({ key: 'month', label: 'Month', percent: 38 })],
    });
    const training: Training[] = [
      { account: 'claude', state: 'on', note: 'Help improve Claude is on.', asOf: NOW - 60_000, canStop: true, url: 'https://claude.ai/settings/data-privacy-controls' },
      { account: 'cursor', state: 'on', note: 'Privacy mode is off.', asOf: NOW - 60_000, canStop: false, url: null },
    ];

    const host = mountBar([claude, cursor], training);
    const chipOf = (name: string) =>
      Array.from(host.querySelectorAll<HTMLButtonElement>('.ca-statusbar-accts .ca-uchip')).find(
        (c) => c.querySelector('.ca-uchip-name')?.textContent === name,
      )!;

    act(() => {
      chipOf('claude').dispatchEvent(new MouseEvent('mouseover', { bubbles: true, relatedTarget: document.body }));
      vi.advanceTimersByTime(200);
    });
    const card = document.querySelector('.ca-usage-popover')!;
    expect(card).toBeTruthy();
    expect(card.querySelector('.ca-ucard-email')?.textContent).toBe('sam@home.example');
    expect(chipOf('claude').getAttribute('aria-label')).toContain('claude, Max 20x, sam@home.example.');

    act(() => {
      chipOf('claude').dispatchEvent(new MouseEvent('mouseout', { bubbles: true, relatedTarget: document.body }));
      chipOf('cursor').dispatchEvent(new MouseEvent('mouseover', { bubbles: true, relatedTarget: document.body }));
      vi.advanceTimersByTime(200);
    });
    const nextCard = document.querySelector('.ca-usage-popover')!;
    expect(nextCard.querySelector('.ca-uchip-name')?.textContent).toBe('cursor');
    expect(nextCard.querySelector('.ca-ucard-email')).toBeNull();
  });

  it('includes the email in the chip tooltip when no hover popover opens', () => {
    const codex = fx.usage({
      account: 'codex',
      harness: 'codex',
      plan: 'Pro',
      asOf: NOW - 60_000,
      meters: [fx.meter({ key: '5h', label: '5h', percent: 20 })],
      signedInAs: { email: 'sam@work.example' },
    });
    const host = mountBar([codex]);
    const chip = host.querySelector<HTMLButtonElement>('.ca-statusbar-accts .ca-uchip')!;
    expect(chip.title).toContain('sam@work.example');
    expect(chip.title).toContain('Click to start a session on it');
    expect(chip.getAttribute('aria-label')).toContain('codex, Pro, sam@work.example.');
  });
});

describe('StatusBar command lines', () => {
  const version = (account: string, over: Partial<CliVersion> = {}): CliVersion => ({ account, installed: '0.177.3', latest: '0.180.0', outdated: true, update: 'codex update', note: null, ...over });
  const codex = (account: string) => fx.usage({ account, harness: 'codex', plan: 'Pro', asOf: NOW - 60_000, meters: [fx.meter({ key: '5h', label: '5h', percent: 20 })] });
  const chips = (host: HTMLElement) => Array.from(host.querySelectorAll<HTMLButtonElement>('.ca-statusbar-accts .ca-uchip'));

  it('marks an account whose command line is behind, and its card updates it', () => {
    vi.useFakeTimers();
    const onUpdate = vi.fn();
    const host = mountBar([codex('codex'), codex('codex-work'), fx.usage({ account: 'claude' })], undefined, { list: [version('codex'), version('codex-work'), version('claude', { installed: '2.1.358', latest: '2.1.358', outdated: false, update: 'claude update' })], onUpdate });
    const [own, , claude] = chips(host);
    expect(chips(host).map((c) => !!c.querySelector('.ca-uchip-update'))).toEqual([true, true, false]);
    expect(own.title).toBe('');
    expect(own.getAttribute('aria-label')).toContain('Codex 0.177.3, 0.180.0 is out');
    expect(claude.title).toContain('Claude Code 2.1.358, up to date');

    act(() => {
      own.dispatchEvent(new MouseEvent('mouseover', { bubbles: true, relatedTarget: document.body }));
      vi.advanceTimersByTime(200);
    });
    const card = document.querySelector('.ca-usage-popover.has-buttons')!;
    expect(card.querySelector('.ca-cli-update-title')?.textContent).toBe('Codex 0.180.0 is out');
    expect(card.querySelector('.ca-cli-update-text')?.textContent).toContain('The update covers codex-work too.');
    act(() => card.querySelector<HTMLButtonElement>('.ca-cli-update button')!.click());
    expect(onUpdate).toHaveBeenCalledExactlyOnceWith('codex', 'codex');
    act(() => void vi.advanceTimersByTime(200));
    expect(document.querySelector('.ca-usage-popover')).toBeNull();
  });

  it('marks nothing before the versions are read, or where the newest isn’t known', () => {
    const host = mountBar([codex('codex')], undefined, { list: [version('codex', { latest: null, outdated: false, note: 'Couldn’t read it.' })] });
    expect(host.querySelector('.ca-uchip-update')).toBeNull();
    expect(chips(host)[0].title).toContain('Codex 0.177.3 ·');
    cleanup?.();
    cleanup = null;
    expect(mountBar([codex('codex')]).querySelector('.ca-uchip-update')).toBeNull();
  });
});

describe('StatusBar resets about to expire', () => {
  const HOUR = 60 * 60_000;
  const codex = fx.usage({ account: 'codex', harness: 'codex', asOf: NOW - 60_000, meters: [fx.meter({ key: 'week', label: 'Week', percent: 21 })] });
  const holding = (over: Partial<Resets> = {}): Resets => ({
    account: 'codex',
    available: 1,
    credits: [{ id: 'c0', title: 'Full reset', description: null, grantedAt: null, expiresAt: NOW + 5 * HOUR }],
    canUse: true,
    note: null,
    asOf: NOW,
    usesAt: NOW + 4 * HOUR,
    ...over,
  });
  const card = () => document.querySelector('.ca-usage-popover.has-buttons');
  const press = (text: string) => act(() => [...card()!.querySelectorAll('button')].find((b) => (b.textContent || b.getAttribute('aria-label')) === text)!.click());
  /** The bar, whose resets the returned function changes. */
  function mount(resets: Resets[], on: { use?: (account: string, credit?: string) => void; letGo?: (account: string, credit: string) => void } = {}) {
    globalThis.ResizeObserver ??= class {
      observe() {}
      unobserve() {}
      disconnect() {}
    } as unknown as typeof ResizeObserver;
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    cleanup = () => {
      act(() => root.unmount());
      host.remove();
    };
    const show = (list: Resets[]) => act(() => root.render(<StatusBar usage={[fx.usage({ account: 'claude' }), codex]} now={NOW} resets={list} onUseReset={on.use} onLetExpire={on.letGo} onQuick={() => {}} onAnalytics={() => {}} onSignIn={() => {}} />));
    show(resets);
    return show;
  }

  afterEach(() => localStorage.clear());

  it('opens the account’s card by itself, once, and a press elsewhere leaves it', () => {
    const show = mount([holding()]);
    expect(card()?.querySelector('.ca-uchip-name')?.textContent).toBe('codex');
    expect(card()?.textContent).toContain('Limit reset expires in 5h');
    act(() => void document.body.dispatchEvent(new MouseEvent('pointerdown', { bubbles: true })));
    expect(card()).toBeTruthy();
    press('Close');
    expect(card()).toBeNull();
    show([holding()]);
    expect(card()).toBeNull();
    // Closed for that one, for good; what came of it is news of its own.
    show([holding({ available: 0, credits: [], usesAt: null, used: { credit: 'c0', title: 'Full reset', at: NOW - HOUR } })]);
    expect(card()?.textContent).toContain('Codealong used a limit reset');
  });

  it('lets it expire, or uses it once the card has been up a moment', () => {
    const [use, letGo] = [vi.fn(), vi.fn()];
    const clock = vi.spyOn(performance, 'now').mockReturnValue(10_000);
    mount([holding()], { use, letGo });
    press('Use it now');
    expect(use).not.toHaveBeenCalled();
    clock.mockReturnValue(11_000);
    press('Use it now');
    expect(use).toHaveBeenCalledExactlyOnceWith('codex', 'c0');
    expect(card()).toBeNull();
    clock.mockRestore();
    cleanup?.();
    localStorage.clear();
    mount([holding()], { use, letGo });
    press('Let it expire');
    expect(letGo).toHaveBeenCalledExactlyOnceWith('codex', 'c0');
    expect(card()).toBeNull();
  });

  it('opens nothing for one Codealong won’t use', () => {
    mount([holding({ usesAt: null })]);
    expect(card()).toBeNull();
    expect(document.querySelector('.ca-statusbar-accts .ca-uchip-resets')).toBeTruthy();
  });
});

describe('StatusBar privacy checks', () => {
  it('lists failing privacy checks in the hover card, shows boundary override, and calls onFixPrivacy', () => {
    vi.useFakeTimers();
    const onFixPrivacy = vi.fn();
    const claude = fx.usage({ account: 'claude', plan: 'Max', asOf: NOW - 60_000, meters: [fx.meter({ key: '5h', label: '5h', percent: 30 })] });
    const codex = fx.usage({ account: 'codex', harness: 'codex', plan: 'Pro', asOf: NOW - 60_000, meters: [fx.meter({ key: '5h', label: '5h', percent: 20 })] });
    const training: Training[] = [
      {
        account: 'claude',
        state: 'off',
        note: 'Help improve Claude is off.',
        canStop: false,
        url: null,
        asOf: NOW - 60_000,
        level: 'private',
        boundary: 'authorized',
        checks: [
          { id: 'training', label: 'Model training', level: 'no-training', state: 'off', note: 'Off.', canFix: false, local: false },
          { id: 'error-reporting', label: 'Error reporting', level: 'private', state: 'on', note: 'DISABLE_ERROR_REPORTING is unset.', canFix: true, local: true },
          { id: 'feedback-survey', label: 'Feedback surveys', level: 'private', state: 'on', note: 'CLAUDE_CODE_DISABLE_FEEDBACK_SURVEY is unset.', canFix: true, local: true },
        ],
      },
      {
        account: 'codex',
        state: 'on',
        note: 'Training is on.',
        canStop: true,
        url: null,
        asOf: NOW - 60_000,
        level: 'off',
        checks: [{ id: 'training', label: 'Model training', level: 'no-training', state: 'on', note: 'Training is on.', canFix: true, local: false }],
      },
    ];

    const host = mountBar([claude, codex], training, { onFixPrivacy });
    const chipOf = (name: string) =>
      Array.from(host.querySelectorAll<HTMLButtonElement>('.ca-statusbar-accts .ca-uchip')).find(
        (c) => c.querySelector('.ca-uchip-name')?.textContent === name,
      )!;

    // Account with level 'off' is not flagged.
    expect(chipOf('codex').classList.contains('is-training')).toBe(false);
    expect(chipOf('claude').classList.contains('is-training')).toBe(true);
    expect(chipOf('claude').getAttribute('aria-label')).toContain('2 privacy settings are on: Error reporting, Feedback surveys');

    act(() => {
      chipOf('claude').dispatchEvent(new MouseEvent('mouseover', { bubbles: true, relatedTarget: document.body }));
      vi.advanceTimersByTime(200);
    });
    const card = document.querySelector('.ca-usage-popover.has-buttons')!;
    expect(card.querySelector('.ca-training-title')?.textContent).toBe('2 privacy settings are on');
    expect(Array.from(card.querySelectorAll('.ca-training-list li')).map((el) => el.textContent)).toEqual([
      'Error reporting: DISABLE_ERROR_REPORTING is unset.',
      'Feedback surveys: CLAUDE_CODE_DISABLE_FEEDBACK_SURVEY is unset.',
    ]);
    expect(card.textContent).toContain('Private level from authorized boundary');

    const fixBtn = Array.from(card.querySelectorAll<HTMLButtonElement>('button')).find((b) => b.textContent?.trim() === 'Fix privacy settings')!;
    act(() => fixBtn.click());
    expect(onFixPrivacy).toHaveBeenCalledExactlyOnceWith('claude');
    expect(document.querySelector('.ca-usage-popover')).toBeNull();
  });
});

describe('StatusBar account defaults', () => {
  const sampleDefaults = (over: Partial<AccountDefaults> = {}): AccountDefaults => ({
    account: 'claude',
    mode: 'auto',
    modeSkips: false,
    modes: [
      { id: 'default', kind: 'asks', label: 'Manual', detail: 'Asks before editing files or running commands' },
      { id: 'auto', kind: 'auto', label: 'Auto', detail: 'A classifier allows what looks safe' },
      { id: 'bypassPermissions', kind: 'skips', label: 'Bypass', detail: 'Does everything without asking' },
    ],
    modeSource: '~/.claude/settings.json',
    secondaryMode: null,
    model: 'opus[1m]',
    modelLabel: 'Opus 5.6 (1M context)',
    models: [
      { id: 'opus[1m]', label: 'Opus 5.6 (1M context)' },
      { id: 'sonnet', label: 'Sonnet 5.6' },
      { id: 'haiku', label: 'Haiku 5.5', detail: 'Takes no effort' },
    ],
    modelSource: '~/.claude/settings.json',
    effort: null,
    harnessEffort: null,
    nativeEffort: 'xhigh',
    start: 'codealong',
    startPlaces: ['codealong', 'terminal', 'background'],
    settingsPath: '~/.claude/settings.json',
    ...over,
  });

  it('marks Bypass chips with a red bolt, edits mode/model/effort/start with Undo, and pins open while model menu is open', async () => {
    vi.useFakeTimers();
    const claude = fx.usage({ account: 'claude', plan: 'Max', asOf: NOW - 60_000, meters: [fx.meter({ key: 'week', label: 'Week', percent: 29 })] });
    const claude2 = fx.usage({ account: 'claude2', plan: 'Max', asOf: NOW - 60_000, meters: [fx.meter({ key: 'week', label: 'Week', percent: 12 })] });
    let current = sampleDefaults();
    const onSaveDefault = vi.fn(async (_account: string, change: AccountDefaultChange): Promise<AccountDefaultSaved> => {
      if (change.field === 'mode') {
        current = { ...current, mode: change.value, modeSkips: change.value === 'bypassPermissions' };
        return { defaults: current, savedTo: '~/.claude/settings.json' };
      }
      if (change.field === 'model') {
        const label = current.models.find((m) => m.id === change.value)?.label ?? change.value;
        current = { ...current, model: change.value, modelLabel: label };
        return { defaults: current, savedTo: '~/.claude/settings.json' };
      }
      if (change.field === 'effort') {
        current = { ...current, effort: change.value };
        return { defaults: current, savedTo: 'config.toml' };
      }
      current = { ...current, start: change.value };
      return { defaults: current, savedTo: 'config.toml' };
    });
    const onOpenSettings = vi.fn();
    const onOpenAccountSettings = vi.fn();

    if (typeof globalThis.ResizeObserver === 'undefined') {
      globalThis.ResizeObserver = class {
        observe() {}
        unobserve() {}
        disconnect() {}
      } as unknown as typeof ResizeObserver;
    }
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    cleanup = () => {
      act(() => root.unmount());
      host.remove();
    };
    act(() => {
      root.render(
        <StatusBar
          usage={[claude, claude2]}
          now={NOW}
          defaults={[current, sampleDefaults({ account: 'claude2', mode: 'bypassPermissions', modeSkips: true })]}
          terminal="Rex"
          onSaveDefault={onSaveDefault}
          onOpenSettings={onOpenSettings}
          onOpenAccountSettings={onOpenAccountSettings}
          onQuick={() => {}}
          onAnalytics={() => {}}
          onSignIn={() => {}}
        />,
      );
    });

    const chipOf = (name: string) =>
      Array.from(host.querySelectorAll<HTMLButtonElement>('.ca-statusbar-accts .ca-uchip')).find(
        (c) => c.querySelector('.ca-uchip-name')?.textContent === name,
      )!;

    // Bypass chip gets the red bolt beside its name, without attention tint.
    expect(chipOf('claude').querySelector('.ca-uchip-skips')).toBeNull();
    expect(chipOf('claude2').querySelector('.ca-uchip-skips')).toBeTruthy();
    expect(chipOf('claude2').classList.contains('is-training')).toBe(false);

    // Hover opens the defaults card even with no collapse/flags.
    act(() => {
      chipOf('claude').dispatchEvent(new MouseEvent('mouseover', { bubbles: true, relatedTarget: document.body }));
      vi.advanceTimersByTime(200);
    });
    const card = () => document.querySelector<HTMLElement>('.ca-usage-popover.has-defaults')!;
    expect(card()).toBeTruthy();
    expect(card().textContent).toContain('Opus 5.6 (1M)');
    expect(card().textContent).toContain('inherited');

    // Direct save on Mode switch shows Saved status + Undo, and updates chip bolt.
    const bypassBtn = card().querySelector<HTMLButtonElement>('.ca-modeseg button[aria-label="Bypass"]')!;
    await act(async () => {
      bypassBtn.click();
    });
    expect(onSaveDefault).toHaveBeenCalledWith('claude', { field: 'mode', value: 'bypassPermissions' });
    expect(card().querySelector('.ca-defaults-status.is-saved')?.textContent).toContain('Saved to ~/.claude/settings.json');
    expect(chipOf('claude').querySelector('.ca-uchip-skips')).toBeTruthy();

    // Clicking Undo restores Auto.
    const undoBtn = card().querySelector<HTMLButtonElement>('.ca-defaults-status .ca-linkbtn')!;
    await act(async () => {
      undoBtn.click();
    });
    expect(onSaveDefault).toHaveBeenLastCalledWith('claude', { field: 'mode', value: 'auto' });
    expect(chipOf('claude').querySelector('.ca-uchip-skips')).toBeNull();

    // Opening the Model picker pins the card open when leaving or crossing another chip; Escape closes only the menu.
    const modelBtn = card().querySelector<HTMLButtonElement>('.ca-defaults-model')!;
    act(() => modelBtn.click());
    expect(document.querySelector('.ca-defaults-menu')).toBeTruthy();
    act(() => {
      card().dispatchEvent(new MouseEvent('mouseout', { bubbles: true, relatedTarget: document.body }));
      chipOf('claude2').dispatchEvent(new MouseEvent('mouseover', { bubbles: true, relatedTarget: document.body }));
      vi.advanceTimersByTime(300);
    });
    expect(card().querySelector('.ca-uchip-name')?.textContent).toBe('claude');
    expect(document.querySelector('.ca-defaults-menu')).toBeTruthy();

    act(() => {
      document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    });
    expect(document.querySelector('.ca-defaults-menu')).toBeNull();
    expect(card()).toBeTruthy();

    // Picking a model saves it.
    act(() => modelBtn.click());
    const sonnetOpt = Array.from(document.querySelectorAll<HTMLButtonElement>('.ca-defaults-menu .ca-picker-opt')).find((b) => b.textContent?.includes('Sonnet 5.6'))!;
    await act(async () => {
      sonnetOpt.click();
    });
    expect(onSaveDefault).toHaveBeenLastCalledWith('claude', { field: 'model', value: 'sonnet' });

    // Footer links open Settings › Accounts and native settings.
    const settingsLink = Array.from(card().querySelectorAll<HTMLButtonElement>('.ca-defaults-foot button')).find((b) => b.textContent?.includes('Settings'))!;
    act(() => settingsLink.click());
    expect(onOpenSettings).toHaveBeenCalledExactlyOnceWith('claude');
    expect(document.querySelector('.ca-usage-popover')).toBeNull();
  });

  it('reconciles key-reordered save replies with later outside board changes and handles unset modes without broken Undo', async () => {
    vi.useFakeTimers();
    const initial: AccountDefaults = {
      account: 'claude',
      mode: null,
      modeSkips: false,
      modes: [
        { id: 'default', kind: 'asks', label: 'Manual', detail: 'Asks first' },
        { id: 'auto', kind: 'auto', label: 'Auto', detail: 'Classifier' },
        { id: 'bypassPermissions', kind: 'skips', label: 'Bypass', detail: 'Skips approvals' },
      ],
      modeSource: '~/.claude/settings.json',
      secondaryMode: null,
      model: 'opus[1m]',
      modelLabel: 'Opus 5.6 (1M context)',
      models: [{ id: 'opus[1m]', label: 'Opus 5.6 (1M context)' }],
      modelSource: '~/.claude/settings.json',
      effort: null,
      harnessEffort: null,
      nativeEffort: 'xhigh',
      start: 'codealong',
      startPlaces: ['codealong', 'terminal'],
      settingsPath: '~/.claude/settings.json',
    };
    const sortKeys = (d: AccountDefaults): AccountDefaults =>
      Object.fromEntries(Object.keys(d).sort().map((k) => [k, d[k as keyof AccountDefaults]])) as AccountDefaults;

    const onSaveDefault = vi.fn(async (_account: string, change: AccountDefaultChange): Promise<AccountDefaultSaved> => {
      if (change.field === 'mode') {
        const picked = initial.modes.find((m) => m.id === change.value);
        // Simulate `calls!` (`serde_json::to_value`) returning alphabetically sorted JSON keys.
        return {
          defaults: sortKeys({ ...initial, mode: change.value, modeSkips: picked?.kind === 'skips' }),
          savedTo: '~/.claude/settings.json',
        };
      }
      return { defaults: sortKeys(initial), savedTo: 'config.toml' };
    });

    const usage = [fx.usage({ account: 'claude', meters: [fx.meter({ key: '5h', label: '5h', percent: 10 })] })];
    const renderWith = (defaults: AccountDefaults[]) => (
      <StatusBar usage={usage} now={NOW} onQuick={() => {}} onAnalytics={() => {}} onSignIn={() => {}} defaults={defaults} terminal="Ghostty" onSaveDefault={onSaveDefault} />
    );
    if (typeof globalThis.ResizeObserver === 'undefined') {
      globalThis.ResizeObserver = class {
        observe() {}
        unobserve() {}
        disconnect() {}
      } as unknown as typeof ResizeObserver;
    }
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    cleanup = () => {
      act(() => root.unmount());
      host.remove();
    };
    act(() => root.render(renderWith([initial])));
    const chip = () => host.querySelector<HTMLButtonElement>('.ca-statusbar-accts .ca-uchip')!;
    const card = () => document.querySelector<HTMLElement>('.ca-usage-popover')!;

    act(() => {
      chip().dispatchEvent(new MouseEvent('mouseover', { bubbles: true, relatedTarget: document.body }));
      vi.advanceTimersByTime(200);
    });
    // Unset mode shows no selected option, explains harness default, and lets Manual be clicked directly.
    expect(card().querySelector('.ca-modeseg button.is-on')).toBeNull();
    expect(card().querySelector('.ca-defaults-said')?.textContent).toContain('Not set');

    const manualBtn = card().querySelector<HTMLButtonElement>('.ca-modeseg button[aria-label="Manual"]')!;
    await act(async () => {
      manualBtn.click();
    });
    expect(onSaveDefault).toHaveBeenCalledWith('claude', { field: 'mode', value: 'default' });
    // Because the prior mode was unset (no matching preset), Undo is omitted.
    expect(card().querySelector('.ca-defaults-status .ca-linkbtn')).toBeNull();

    // Board catches up with struct-ordered keys (different key order from `calls!`), then an
    // external edit switches the account to Bypass: the overlay must not pin stale Manual.
    const boardManual: AccountDefaults = { ...initial, mode: 'default', modeSkips: false };
    act(() => root.render(renderWith([boardManual])));
    const boardBypass: AccountDefaults = { ...initial, mode: 'bypassPermissions', modeSkips: true };
    act(() => root.render(renderWith([boardBypass])));

    expect(chip().querySelector('.ca-uchip-skips')).toBeTruthy();
    expect(card().querySelector('.ca-modeseg button.is-on')?.textContent).toContain('Bypass');
  });
});
