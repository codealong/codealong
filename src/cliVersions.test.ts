import { describe, expect, it } from 'vitest';
import { alsoUpdated, behind, cliVersionOf, updateText, updateTitle, versionWords, type Behind } from './cliVersions';
import * as fx from './testing/fixtures';
import type { CliVersion } from './types';

const version = (over: Partial<CliVersion> = {}): CliVersion => ({ account: 'codex', installed: '0.177.3', latest: '0.180.0', outdated: true, update: 'codex update', note: null, ...over });

describe('an account’s command line', () => {
  it('is marked only when there’s a newer one and something to bring it here', () => {
    expect(behind(version())).toBe(true);
    expect(behind(version({ outdated: false, latest: '0.177.3' }))).toBe(false);
    expect(behind(version({ update: null }))).toBe(false);
    expect(behind(undefined)).toBe(false);
    expect(cliVersionOf([version()], 'claude')).toBeUndefined();
  });

  it('says its version, and that it’s up to date only when the newest is known', () => {
    expect(versionWords('codex', version())).toBe('Codex 0.177.3, 0.180.0 is out');
    expect(versionWords('claude', version({ installed: '2.1.358', latest: '2.1.358', outdated: false }))).toBe('Claude Code 2.1.358, up to date');
    expect(versionWords('claude', version({ installed: '2.1.358', latest: null, outdated: false, note: 'Couldn’t read it.' }))).toBe('Claude Code 2.1.358');
    expect(versionWords('claude', version({ installed: null, latest: null, outdated: false }))).toBeNull();
  });

  it('names the other accounts an update brings along: the same harness’s, on the same program', () => {
    const usage = ['claude', 'claude2', 'claude-work', 'claude-own'].map((account) => fx.usage({ account })).concat(fx.usage({ account: 'codex', harness: 'codex' }));
    const claude = (account: string, over: Partial<CliVersion> = {}) => version({ account, installed: '2.1.354', latest: '2.1.358', update: 'claude update', ...over });
    const list = [claude('claude'), claude('claude2'), claude('claude-work'), claude('claude-own', { installed: '2.1.340' }), version()];
    expect(alsoUpdated('claude', usage, list)).toEqual(['claude2', 'claude-work']);
    expect(alsoUpdated('codex', usage, list)).toEqual([]);
    const v = list[0] as Behind;
    expect(updateTitle('claude', v)).toBe('Claude Code 2.1.358 is out');
    expect(updateText(v, ['claude2', 'claude-work'])).toBe('You have 2.1.354. The update covers claude2 and claude-work too. Sessions already running stay on it until they’re resumed.');
    expect(updateText(v, ['claude2'])).toContain('The update covers claude2 too.');
    expect(updateText(v, [])).toBe('You have 2.1.354. Sessions already running stay on it until they’re resumed.');
  });
});
