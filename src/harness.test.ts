import { describe, expect, it } from 'vitest';
import { ACCOUNT_HARNESSES, EDITS, FRESH_SIDES, HARNESSES, HARNESS_APP, HARNESS_WORD, MOVES_ACCOUNTS, MOVES_FOLDERS, NAME_KEPT, TAKES_BETWEEN_STEPS, draws, drawersSaid, editsHeld, harnessOfKey, nameShown, removesHeld, renames, sendsAllHeld, sendsHeldNow, sessionName, sessionPlace, usageNote } from './harness';
import { setPlatform } from './platform';
import type { Session, Usage } from './types';

describe('what a held message’s buttons say', () => {
  it('names each, since a tooltip is all its icon has', () => {
    for (const harness of ['claude', 'codex', null] as const) {
      expect(sendsHeldNow(harness)).toMatch(/^Send now/);
      expect(editsHeld(harness)).toMatch(/^Edit/);
      expect(removesHeld(harness)).toMatch(/^Remove/);
    }
  });

  it('says ⌃⏎ in the empty box sends them too, as this platform has it, only where that box is', () => {
    setPlatform('mac');
    expect(sendsHeldNow('codex')).not.toContain('⌃⏎');
    expect(sendsHeldNow('codex', true)).toBe('Send now: into the turn it’s taking, rather than once this turn ends. ⌃⏎ in the empty box sends all you have queued');
    expect(sendsHeldNow('claude', true)).toMatch(/\. ⌃⏎ in the empty box sends all you have queued$/);
    setPlatform('linux');
    expect(sendsHeldNow('claude', true)).toContain('Ctrl+Shift+Enter in the empty box');
    setPlatform(null);
  });

  it('says Claude Code sends all it holds, and doesn’t cut a command short', () => {
    expect(sendsAllHeld('claude')).toBe(true);
    expect(sendsAllHeld('codex')).toBe(false);
    // One Codealong runs itself, whose queue Codealong holds.
    expect(sendsAllHeld(null)).toBe(false);
    expect(sendsHeldNow('claude')).toContain('everything it holds');
    expect(sendsHeldNow('claude')).toContain('goes on in the background');
  });

  it('says what Claude Code does to the rest, as it gives back all it holds', () => {
    expect(removesHeld('claude')).toContain('the others go back in after it');
    expect(editsHeld('claude')).toContain('the others go back in after it');
    expect(removesHeld('codex')).toBe('Remove, so it’s never sent');
    expect(editsHeld('codex')).not.toContain('others');
  });
});

describe('usageNote', () => {
  const usage = (u: Partial<Usage>): Usage => ({ account: 'a', harness: 'antigravity', plan: null, meters: [], asOf: null, error: null, needsSignIn: false, loading: false, ...u });
  it('says no limits only where the engine says its harness keeps none', () => {
    expect(usageNote(usage({ harness: 'opencode', noLimits: true, error: 'OpenCode bills the provider you bring.' }))).toBe('No limits to show');
    // Antigravity's quotas are read through its command line, so a read that failed says so.
    expect(usageNote(usage({ error: "Couldn't read usage: `agy` didn't answer in 30 seconds" }))).toBe('Usage unavailable');
    expect(usageNote(usage({ harness: 'claude', rateLimited: true, error: "Couldn't read usage: rate limited, trying again in a few minutes" }))).toBe('Rate limited');
    expect(usageNote(usage({ loading: true }))).toBe('Reading…');
    expect(usageNote(usage({ needsSignIn: true }))).toBe('Not signed in');
    expect(usageNote(usage({ harness: 'codex' }))).toBe('No turns yet');
    expect(usageNote(undefined)).toBe('No usage yet');
  });
});

describe('sessionName', () => {
  it('makes a name one line, as the engine does', () => {
    expect(sessionName('  Fix the\nlogin   redirect\t')).toBe('Fix the login redirect');
    expect(sessionName('a\u{200b}b\u{202e}c\u{feff}')).toBe('a b c');
    expect(sessionName('x'.repeat(250))).toHaveLength(200);
    expect(sessionName(`${'x'.repeat(199)} y`)).toBe('x'.repeat(199));
    expect(sessionName(' \n\u{200b} ')).toBe('');
  });
});

describe('nameShown', () => {
  it('shows a name as the board does', () => {
    expect(nameShown('Use `vitest`')).toBe("Use 'vitest'");
    expect(nameShown('y'.repeat(90))).toBe('y'.repeat(90));
    expect(nameShown(`${'y'.repeat(88)} zz`)).toBe(`${'y'.repeat(88)}…`);
  });
});

describe('renames', () => {
  it('names what Claude Code, Codex, OpenCode and Antigravity keep, here and on other devices', () => {
    expect(harnessOfKey('@k3j9:codex:codex:0199')).toBe('codex');
    expect(harnessOfKey('nothing')).toBeNull();
    expect(renames({ key: 'claude:claude2:9f62' })).toBe(true);
    expect(renames({ key: 'opencode:opencode:ses_1' })).toBe(true);
    expect(renames({ key: 'antigravity:antigravity:c1' })).toBe(true);
    expect(renames({ key: '@k3j9:codex:codex:0199' })).toBe(true);
    // Codex refuses an archived thread, and Cursor's sessions aren't Codealong's to name.
    expect(renames({ key: 'codex:codex:0199', archived: true })).toBe(false);
    expect(renames({ key: 'cursor:cursor:c1' })).toBe(false);
  });
});

describe('sessionPlace', () => {
  const s = (o: Partial<Session>) => ({ hosted: false, surface: 'cli', harness: 'claude', ...o }) as Session;
  it('says the terminal a session runs in, else the one config.toml names', () => {
    expect(sessionPlace(s({ terminal: 'Rex' }), 'Ghostty')).toBe('Rex');
    expect(sessionPlace(s({}), 'Ghostty')).toBe('Ghostty');
    expect(sessionPlace(s({ surface: 'app' }), 'Ghostty')).toBe('Claude app');
    expect(sessionPlace(s({ hosted: true, terminal: 'Rex' }), 'Ghostty')).toBe('Codealong');
  });
});

describe('draws', () => {
  it('has Antigravity draw on macOS alone, where its JPEGs can be made PNGs, and Codex everywhere', () => {
    try {
      setPlatform('mac');
      expect(draws('codex') && draws('antigravity')).toBe(true);
      for (const p of ['linux', 'windows'] as const) {
        setPlatform(p);
        expect(draws('codex')).toBe(true);
        expect(draws('antigravity')).toBe(false);
      }
      expect(draws('claude')).toBe(false);
    } finally {
      setPlatform(null);
    }
  });

  it('returns false for an unknown harness string instead of throwing during Settings render', () => {
    try {
      for (const p of ['mac', 'linux', 'windows'] as const) {
        setPlatform(p);
        expect(draws('unknown-harness')).toBe(false);
        expect(draws('')).toBe(false);
      }
    } finally {
      setPlatform(null);
    }
  });

  it('names only the harnesses that draw here as ones to add, so Linux and Windows aren’t told Antigravity', () => {
    try {
      setPlatform('mac');
      expect(drawersSaid()).toBe('Codex or Antigravity');
      for (const p of ['linux', 'windows'] as const) {
        setPlatform(p);
        expect(drawersSaid()).toBe('Codex');
      }
    } finally {
      setPlatform(null);
    }
  });
});

describe('generated harness capability tables', () => {
  it('derives every UI harness list and label from Rust Adapter::caps', () => {
    expect(HARNESSES).toEqual(['claude', 'codex', 'opencode', 'antigravity', 'cursor', 'aside']);
    expect(ACCOUNT_HARNESSES).toEqual(['claude', 'codex', 'opencode', 'antigravity', 'cursor']);
    expect(HARNESS_WORD).toEqual({ claude: 'Claude Code', codex: 'Codex', opencode: 'OpenCode', antigravity: 'Antigravity', cursor: 'Cursor', aside: 'Aside' });
    expect(HARNESS_APP).toEqual({ claude: 'Claude app', codex: 'Codex', opencode: 'OpenCode', antigravity: 'Antigravity', cursor: 'Cursor', aside: 'Aside' });
    expect(MOVES_ACCOUNTS).toEqual(['claude']);
    expect(MOVES_FOLDERS).toEqual(['claude']);
    expect(FRESH_SIDES).toEqual(['claude', 'codex']);
    expect(EDITS).toEqual(['claude', 'codex', 'opencode']);
    expect(TAKES_BETWEEN_STEPS).toEqual(['claude', 'opencode', 'aside']);
    expect(NAME_KEPT.claude).toContain('/resume');
    expect(NAME_KEPT.cursor).toBe('');
    expect(NAME_KEPT.aside).toBe('');
  });
});
