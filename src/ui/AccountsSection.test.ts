import { describe, expect, it } from 'vitest';
import { ACCOUNT_HARNESSES, HARNESSES } from '../harness';
import type { FoundAccount } from '../types';
import { accountStartPlaces, browserProfilesFor, canSignIn, chromeTagTone, chromeWords, commandOf, foundNote, missingCliNote, monthlyOf, offersBrowserProfile, placeName, signedOutNote, startPlaceOf, startPlaces, suggestAccount } from './AccountsSection';

describe('ACCOUNT_HARNESSES', () => {
  it('excludes Aside browser integration from coding-subscription accounts', () => {
    expect(HARNESSES).toContain('aside');
    expect(ACCOUNT_HARNESSES).not.toContain('aside');
  });
});

describe('suggestAccount', () => {
  const taken = [{ name: 'claude', harness: 'claude' as const, home: '~/.claude', command: 'claude' }];

  it('suggests the next free name, with its own folder and command', () => {
    expect(suggestAccount('claude', taken)).toMatchObject({ name: 'claude2', home: '~/.claude2', command: 'CLAUDE_CONFIG_DIR=~/.claude2 claude' });
  });

  it('takes the name another Mac has it by when that’s free here, and the next free one when it isn’t', () => {
    expect(suggestAccount('codex', taken, 'codex-work')).toMatchObject({ name: 'codex-work', home: '~/.codex-work', command: 'CODEX_HOME=~/.codex-work codex' });
    expect(suggestAccount('claude', taken, 'claude')).toMatchObject({ name: 'claude2', home: '~/.claude2' });
  });
});

describe('monthlyOf', () => {
  it('reads a plan price as typed, a dollar sign and commas too, and nothing for one it can’t', () => {
    expect(monthlyOf('200')).toBe(200);
    expect(monthlyOf(' $1,250.50 ')).toBe(1250.5);
    expect(monthlyOf('')).toBeNull();
    expect(monthlyOf('lots')).toBeNull();
    expect(monthlyOf('-5')).toBeNull();
  });
});

const NOW = Date.UTC(2026, 8, 25, 12);
const DAY = 24 * 60 * 60 * 1000;

function found(over: Partial<FoundAccount>): FoundAccount {
  return { name: 'claude-work', harness: 'claude', home: '~/.claude-work', command: null, via: null, state: 'active', signedIn: false, folderExists: true, email: null, signInNote: null, lastUsed: null, new: true, ...over };
}

describe('foundNote', () => {
  it('says who is signed in and when it was used', () => {
    expect(foundNote(found({ signedIn: true, email: 'me@example.com', lastUsed: NOW - 3 * DAY }), NOW)).toBe('Signed in as me@example.com, used 3d ago');
    expect(foundNote(found({ lastUsed: NOW - 2 * 60 * 60 * 1000 }), NOW)).toBe('Not signed in, used 2h ago');
  });

  it('says what a harness that brings other providers is signed in to', () => {
    const opencode = { harness: 'opencode' as const, state: 'signedIn' as const, signedIn: true };
    expect(foundNote(found({ ...opencode, signInNote: 'Free models only' }), NOW)).toBe('Free models only, no sessions yet');
    expect(foundNote(found({ ...opencode, state: 'active', signInNote: 'Signed in to Anthropic', lastUsed: NOW - DAY }), NOW)).toBe('Signed in to Anthropic, used 1d ago');
  });

  it('says a quiet sign-in has no sessions lately', () => {
    expect(foundNote(found({ state: 'signedIn', signedIn: true }), NOW)).toBe('Signed in, no sessions yet');
    expect(foundNote(found({ state: 'signedIn', signedIn: true, lastUsed: NOW - 60 * DAY }), NOW)).toBe('Signed in, last used 60d ago');
  });

  it('tells an installed harness from a folder that needs a sign-in', () => {
    expect(foundNote(found({ state: 'idle', folderExists: false }), NOW)).toBe('Installed, not set up yet');
    expect(foundNote(found({ state: 'idle' }), NOW)).toBe('Not signed in');
  });

  it('names your wrapper or alias', () => {
    expect(foundNote(found({ state: 'idle', command: 'cw', via: '~/.zshrc' }), NOW)).toBe('Not signed in · starts with cw from ~/.zshrc');
    // A command Codealong made up isn't yours, so it isn't named here.
    expect(foundNote(found({ state: 'idle', command: 'CLAUDE_CONFIG_DIR=~/.claude-work claude' }), NOW)).toBe('Not signed in');
  });
});

describe('startPlaces', () => {
  it('defaults ACP harnesses to Codealong and offers each app only for its default folder', () => {
    expect(startPlaces('claude', '~/.claude')).toEqual(['codealong', 'terminal', 'background', 'claude-app']);
    expect(startPlaces('claude', '/Users/me/.claude/')).toEqual(['codealong', 'terminal', 'background', 'claude-app']);
    expect(startPlaces('claude', '~/.claude2')).toEqual(['codealong', 'terminal', 'background']);
    expect(startPlaces('codex', '~/.codex')).toEqual(['codealong', 'codex-app', 'terminal', 'background']);
    expect(startPlaces('codex', '/home/me/.codex')).toEqual(['codealong', 'codex-app', 'terminal', 'background']);
    expect(startPlaces('codex', 'C:\\Users\\me\\.codex')).toEqual(['codealong', 'codex-app', 'terminal', 'background']);
    expect(startPlaces('codex', '~/.codex2')).toEqual(['codealong', 'terminal', 'background']);
    expect(startPlaces('opencode', '~/.local/share/opencode')).toEqual(['codealong', 'terminal', 'background']);
    expect(startPlaces('antigravity', '~/.gemini/antigravity')).toEqual(['codealong', 'terminal', 'background']);
    expect(startPlaces('cursor', '~/.cursor')).toEqual(['terminal', 'background']);
    expect(startPlaces('aside', '~/.aside/u/0')).toEqual([]);
  });

  it('narrows unknown or disallowed config.toml start values to null so display falls back to the account default', () => {
    expect(startPlaceOf('cursor', '~/.cursor', 'nowhere')).toBeNull();
    expect(startPlaceOf('cursor', '~/.cursor', 'codealong')).toBeNull();
    expect(startPlaceOf('claude', '~/.claude2', 'claude-app')).toBeNull();
    expect(startPlaceOf('cursor', '~/.cursor', 'background')).toBe('background');
    expect(placeName(startPlaceOf('cursor', '~/.cursor', 'nowhere') ?? startPlaces('cursor', '~/.cursor')[0], 'Ghostty')).toBe('Ghostty');
    expect(placeName(startPlaceOf('claude', '~/.claude2', 'claude-app') ?? startPlaces('claude', '~/.claude2')[0], 'Ghostty')).toBe('Codealong');
    // Engine-reported `startPlaces` honors absolute default homes outside `/Users` (e.g. Linux `/home/me` or custom `$HOME`).
    const customAllowed = accountStartPlaces({ harness: 'codex', home: '/srv/me/.codex', startPlaces: ['codealong', 'codex-app', 'terminal', 'background'] });
    expect(startPlaceOf('codex', '/srv/me/.codex', 'codex-app', customAllowed)).toBe('codex-app');
    expect(placeName(startPlaceOf('codex', '/srv/me/.codex', 'codex-app', customAllowed) ?? customAllowed[0], 'Ghostty')).toBe('Codex app');
  });
});

describe('commandOf', () => {
  it('is config.toml’s command, else the harness’s command line, else the account’s name', () => {
    expect(commandOf({ name: 'work', harness: 'cursor', command: 'CURSOR_CONFIG_DIR=~/.work cursor-agent' })).toBe('CURSOR_CONFIG_DIR=~/.work cursor-agent');
    expect(commandOf({ name: 'cursor', harness: 'cursor', command: null })).toBe('cursor-agent');
    expect(commandOf({ name: 'antigravity', harness: 'antigravity', command: null })).toBe('agy');
    expect(commandOf({ name: 'claude2', harness: 'claude', command: null })).toBe('claude2');
  });
});

describe('missingCliNote', () => {
  it('says which command line isn’t here, and nothing when it is', () => {
    expect(missingCliNote({ name: 'cursor', harness: 'cursor', missingCli: 'cursor-agent' })).toBe('cursor-agent, Cursor’s command line, isn’t on this machine, so Codealong starts none of cursor’s sessions that need it. An agent on another account can install it.');
    expect(missingCliNote({ name: 'cursor', harness: 'cursor' })).toBeNull();
  });
});

describe('signedOutNote and canSignIn', () => {
  it('shows the recovery explanation and hides the sign-in button when a CLI is unavailable', () => {
    const switched = { signedIn: false, signInNote: 'cursor-agent switched to Grok Build 2.0.6 (agent-host). Switch back with `cursor-agent update --channel cursor`.' };
    expect(signedOutNote(switched)).toBe(switched.signInNote);
    expect(canSignIn(switched)).toBe(false);

    const unsigned = { signedIn: false, signInNote: null };
    expect(signedOutNote(unsigned)).toBeNull();
    expect(canSignIn(unsigned)).toBe(true);

    const signed = { signedIn: true, signInNote: 'Free models only' };
    expect(signedOutNote(signed)).toBeNull();
    expect(canSignIn(signed)).toBe(false);
  });
});

describe('chromeWords', () => {
  const profiles = [
    { id: 'Work', name: 'Work', dir: 'Profile 3', email: 'me@work.example', browser: 'chrome' as const },
    { id: 'aside:Work', name: 'Work', dir: 'Default', email: 'me@work.example', browser: 'aside' as const },
    { id: 'aside:Personal', name: 'Personal', dir: 'Profile 1', email: 'me@example.com', browser: 'aside' as const },
  ];

  it('names the profile as its browser picker does, however the setting names it', () => {
    expect(chromeWords('work', profiles)).toBe('Chrome’s Work profile');
    expect(chromeWords('me@work.example', profiles)).toBe('Chrome’s Work profile');
    expect(chromeWords('Profile 3', profiles)).toBe('Chrome’s Work profile');
    expect(chromeWords('aside:Work', profiles)).toBe('Aside’s Work profile');
    expect(chromeWords('aside:me@example.com', profiles)).toBe('Aside’s Personal profile');
    expect(chromeWords('aside:Profile 1', profiles)).toBe('Aside’s Personal profile');
  });

  it('says so of one its browser doesn’t have, and keeps it as written where that browser lists none', () => {
    expect(chromeWords('Play', profiles)).toBe('Chrome’s Play profile, which Chrome doesn’t have');
    expect(chromeWords('aside:Play', profiles)).toBe('Aside’s Play profile, which Aside doesn’t have');
    expect(chromeWords('Play', [])).toBe('Chrome’s Play profile');
    expect(chromeWords('aside:Play', [profiles[0]])).toBe('Aside’s Play profile');
  });
});

describe('chromeTagTone and offersBrowserProfile', () => {
  it('shows ok/attn badges for ready and needsSetup and keeps notConfigured quiet', () => {
    expect(chromeTagTone(null)).toBeNull();
    expect(chromeTagTone({ state: 'notConfigured', label: 'Chrome not set up', detail: 'Add MCP.' })).toBeNull();
    expect(chromeTagTone({ state: 'ready', label: 'Chrome ready', detail: 'Paired.' })).toBe('ok');
    expect(chromeTagTone({ state: 'needsSetup', label: 'Remote debugging off', detail: 'Turn on.' })).toBe('attn');
  });

  it('offers the browser profile picker when an account makes pages or reports Chrome status', () => {
    expect(offersBrowserProfile({ makesPages: false })).toBe(false);
    expect(offersBrowserProfile({ makesPages: true })).toBe(true);
    expect(offersBrowserProfile({ makesPages: false, chromeStatus: { state: 'notConfigured', label: 'Chrome not set up', detail: 'Add MCP.' } })).toBe(true);
  });

  it('omits Aside profiles for Chrome-only harnesses (Codex, Antigravity) while keeping them for Claude', () => {
    const mixed = [
      { id: 'Work', name: 'Work', dir: 'Profile 3', email: 'me@work.example', browser: 'chrome' as const },
      { id: 'aside:Work', name: 'Work', dir: 'Default', email: 'me@work.example', browser: 'aside' as const },
    ];
    expect(browserProfilesFor({ makesPages: true }, mixed).map((p) => p.id)).toEqual(['Work', 'aside:Work']);
    expect(browserProfilesFor({ makesPages: false }, mixed).map((p) => p.id)).toEqual(['Work']);
  });
});
