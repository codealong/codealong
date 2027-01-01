import { describe, expect, it } from 'vitest';
import { currentModeOf, defaultsOf, hasDefaultControls, modeIconOf, resolvedEffortOf, shortModelLabel, skipsAriaPhrase } from './accountDefaults';
import type { AccountDefaults } from './types';

function sampleDefaults(over: Partial<AccountDefaults> = {}): AccountDefaults {
  return {
    account: 'claude',
    mode: 'auto',
    modeSkips: false,
    modes: [
      { id: 'default', kind: 'asks', label: 'Manual', detail: 'Asks first' },
      { id: 'auto', kind: 'auto', label: 'Auto', detail: 'Classifier' },
      { id: 'bypassPermissions', kind: 'skips', label: 'Bypass', detail: 'Does everything without asking' },
    ],
    modeSource: '~/.claude/settings.json',
    secondaryMode: null,
    model: 'opus[1m]',
    modelLabel: 'Opus 5.6 (1M context)',
    models: [
      { id: 'opus[1m]', label: 'Opus 5.6 (1M context)' },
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
  };
}

describe('accountDefaults helpers', () => {
  it('finds defaults, resolves icons with overrides, and shortens 1M context labels', () => {
    const d = sampleDefaults();
    expect(defaultsOf([d], 'claude')).toBe(d);
    expect(defaultsOf([d], 'codex')).toBeUndefined();
    expect(currentModeOf(d)?.label).toBe('Auto');
    expect(modeIconOf({ kind: 'asks' })).toBe('user-check');
    expect(modeIconOf({ kind: 'asks', icon: 'lock' })).toBe('lock');
    expect(modeIconOf({ kind: 'skips' })).toBe('bolt');
    expect(shortModelLabel('Opus 5.6 (1M context)')).toBe('Opus 5.6 (1M)');
    expect(shortModelLabel('GPT-6.3 Astra')).toBe('GPT-6.3 Astra');
    expect(hasDefaultControls(d)).toBe(true);
    expect(hasDefaultControls(undefined)).toBe(false);
  });

  it('resolves inherited, overridden, model-restricted, and harness-unsupported effort', () => {
    const inherited = resolvedEffortOf('claude', sampleDefaults({ effort: null, harnessEffort: null, nativeEffort: 'xhigh' }));
    expect(inherited.takesEffort).toBe(true);
    expect(inherited.inherited).toBe('xhigh');
    expect(inherited.tag).toBe('inherited');
    expect(inherited.shownLabel).toBe('Extra');

    const overridden = resolvedEffortOf('claude', sampleDefaults({ effort: 'max', harnessEffort: 'high', nativeEffort: 'xhigh' }));
    expect(overridden.value).toBe('max');
    expect(overridden.tag).toBe('override');
    expect(overridden.shownLabel).toBe('Max');

    const haiku = resolvedEffortOf('claude', sampleDefaults({ model: 'haiku', modelLabel: 'Haiku 5.5' }));
    expect(haiku.takesEffort).toBe(false);
    expect(haiku.note).toBe('Takes no effort');

    const codexSubset = resolvedEffortOf(
      'codex',
      sampleDefaults({
        account: 'codex',
        model: 'gpt-5.5-mini',
        modelLabel: 'GPT-5.5 mini',
        models: [{ id: 'gpt-5.5-mini', label: 'GPT-5.5 mini', efforts: ['low', 'medium', 'high'] }],
        harnessEffort: 'xhigh',
        nativeEffort: null,
      }),
    );
    expect(codexSubset.levels.map((l) => l.id)).toEqual(['low', 'medium', 'high']);
    expect(codexSubset.inherited).toBe('high');

    const codexNativeUnsupported = resolvedEffortOf(
      'codex',
      sampleDefaults({
        account: 'codex',
        model: 'gpt-5.5-mini',
        modelLabel: 'GPT-5.5 mini',
        models: [{ id: 'gpt-5.5-mini', label: 'GPT-5.5 mini', efforts: ['low', 'medium', 'high'] }],
        harnessEffort: null,
        nativeEffort: 'xhigh',
      }),
    );
    expect(codexNativeUnsupported.inherited).toBeNull();

    const agy = resolvedEffortOf('antigravity', sampleDefaults({ account: 'antigravity', nativeEffort: null }));
    expect(agy.takesEffort).toBe(false);
    expect(agy.note).toBe('Antigravity picks its own');
  });

  it('reports skipsAriaPhrase only when modeSkips is true', () => {
    expect(skipsAriaPhrase(sampleDefaults({ mode: 'auto', modeSkips: false }))).toBeNull();
    expect(skipsAriaPhrase(sampleDefaults({ mode: 'bypassPermissions', modeSkips: true }))).toBe('Default mode: Bypass');
  });
});
