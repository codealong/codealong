import { describe, expect, it } from 'vitest';
import { chromeLabel, openLabel, openWhere, openWords, where } from './open';
import * as fx from './testing/fixtures';

const lane = fx.lane({
  id: '/r',
  targets: [
    fx.target({ id: 's|claude:c:1|focus', label: 'Respond in Ghostty' }),
    fx.target({ id: 'l|preview', label: 'Open preview', detail: 'Its server isn’t running', disabled: true }),
  ],
});

describe('open', () => {
  it('says how a session opens as the engine does', () => {
    expect(openLabel(lane, { openTarget: 's|claude:c:1|focus' }, 'Ghostty')).toBe('Respond in Ghostty');
    // One the worktree doesn't list is said in the terminal it runs in, else config.toml's.
    expect(openLabel(lane, { openTarget: 's|claude:c:9|focus', terminal: 'Rex' }, 'Ghostty')).toBe('Show in Rex');
    expect(openLabel(lane, { openTarget: 's|claude:c:9|focus' }, 'Ghostty')).toBe('Show in Ghostty');
    expect(openWords('s|claude:c:2|resume', 'Ghostty')).toBe('Resume in Ghostty');
    expect(openWords('s|claude:c:2|hosted', 'Ghostty')).toBe('Show in main window');
    expect(openWords('s|aside:a:2|aside', 'Ghostty')).toBe('Open in Aside');
    expect(openWords('s|claude:c:2|target', 'Ghostty', 'Atlas Desktop')).toBe('Open in Atlas Desktop');
    expect(openLabel(lane, { openTarget: 's|antigravity:a:3|target', hostApp: { name: 'Atlas Desktop', openable: true } }, 'Ghostty')).toBe('Open in Atlas Desktop');
    expect(openWords('s|x|unknown', 'Ghostty')).toBe('Open');
  });

  it('keeps live URL-only Chrome tabs labeled as Show in Chrome', () => {
    expect(chromeLabel({ tabs: [], open: true, url: 'http://localhost:3000/dashboard', title: 'Dashboard', profile: 'Work', at: 1 })).toBe('Show in Chrome (Work)');
    expect(chromeLabel({ tabs: [12], url: 'https://www.admin.google.com/ac/users', title: 'Users', at: 1 })).toBe('Show in Chrome');
    expect(chromeLabel({ tabs: [], url: 'https://www.admin.google.com/ac/users', title: 'Users', at: 1 })).toBe('Reopen admin.google.com in Chrome');
  });

  it('says why a target can’t open now, and does nothing else', () => {
    const said: string[] = [];
    let before = false;
    openWhere(where(lane, 'l|preview'), { report: { error: (m) => said.push(m), info: () => {} }, from: 'panel', before: () => (before = true) });
    expect(said).toEqual(['Its server isn’t running']);
    expect(before).toBe(false);
  });
});
