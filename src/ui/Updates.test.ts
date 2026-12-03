import { describe, expect, it, vi } from 'vitest';
import type { UpdateView } from '../types';
import { checkedSays, devUpdateWords, heldBuild, switchWords, untilChecked, updateSays } from './Updates';

// The app's side of updates, as a test drives it: a change it pushes, and the moment it's heard.
let push: ((view: UpdateView) => void) | null = null;
let heard: (() => void) | null = null;
let stands: UpdateView = { current: '0.5.0', state: 'checking' };
vi.mock('../api', () => ({
  onUpdateStatus: vi.fn((cb: (view: UpdateView) => void, listening?: () => void) => {
    push = cb;
    heard = listening ?? null;
    return () => {
      push = null;
    };
  }),
  updateStatus: vi.fn(() => Promise.resolve(stands)),
  checkForUpdates: vi.fn(),
  restartToUpdate: vi.fn(),
  switchBuild: vi.fn(),
  askAgent: vi.fn(),
}));

describe('untilChecked', () => {
  it('reads where updates stand only once it hears changes, and waits out the check', async () => {
    const { updateStatus } = await import('../api');
    stands = { current: '0.5.0', state: 'checking' };
    const outcome = untilChecked();
    expect(updateStatus).not.toHaveBeenCalled();
    heard?.();
    await Promise.resolve();
    push?.({ current: '0.5.0', state: 'installing', version: '0.6.0' });
    push?.({ current: '0.5.0', state: 'ready', version: '0.6.0', notes: null, inPlace: true });
    await expect(outcome).resolves.toMatchObject({ state: 'ready', version: '0.6.0' });
    expect(push).toBeNull();
  });

  it('settles at once on what stands when no check is under way', async () => {
    stands = { current: '0.5.0', state: 'off' };
    const outcome = untilChecked();
    heard?.();
    await expect(outcome).resolves.toMatchObject({ state: 'off' });
  });
});

describe('checkedSays', () => {
  it('says what the app menu’s check came to', () => {
    expect(checkedSays({ current: '0.5.0', state: 'upToDate', checkedAt: 0 }, 0)).toBe('Codealong 0.5.0 is the latest version.');
    expect(checkedSays({ current: '0.5.0', state: 'ready', version: '0.6.0', notes: 'Faster', inPlace: true }, 0)).toBe('Codealong 0.6.0 is ready: restart to update from the sidebar.');
    expect(checkedSays({ current: '0.5.0', state: 'failed', error: 'Couldn’t check for updates: offline', at: 0 }, 0)).toBe('Couldn’t check for updates: offline');
    expect(checkedSays({ current: '0.5.0', state: 'off' }, 0)).toBe('This is a development build, which never updates itself.');
  });
});

describe('updateSays', () => {
  it('says whether a newer version is in place or waits for Restart to update to go in', () => {
    expect(updateSays({ current: '0.5.0', state: 'ready', version: '0.6.0', notes: 'Faster', inPlace: true }, 0)).toBe("Codealong 0.6.0 starts when you restart it. What's new: Faster");
    // A Windows setup, a .deb or an .rpm, downloaded and kept (updates.rs `installs_at_once`).
    expect(updateSays({ current: '0.5.0', state: 'ready', version: '0.6.0', notes: null, inPlace: false }, 0)).toBe('Codealong 0.6.0 is downloaded: Restart to update installs it.');
  });
});

describe('a development build behind origin/main', () => {
  const behind = { built: '1a2b3c4d5e6f', commits: 3, source: '/Users/me/projects/codealong', laneId: '/Users/me/projects/codealong', checkedAt: 0 };

  it('says so in Settings, with the commit it was built from', () => {
    expect(updateSays({ current: '0.5.0', state: 'off', behind }, 0)).toBe('This is a development build, from 1a2b3c4d. origin/main has 3 commits since: Update has an agent pull them and relaunch it.');
  });

  it('offers Update in the sidebar, counting what’s new', () => {
    expect(devUpdateWords(behind)).toEqual({ label: 'Update: 3 new commits', title: 'origin/main has 3 new commits since this build of Codealong Dev (1a2b3c4d): an agent pulls them and relaunches it' });
    expect(devUpdateWords({ ...behind, commits: 1 }).label).toBe('Update: 1 new commit');
  });
});

describe('a development build with a newer one kept aside', () => {
  const held = { bundle: '/t/held/Codealong Dev.app', commit: '9f8e7d6c5b4a', clean: true, script: '/Users/me/projects/codealong/scripts/relaunch.sh', heldAt: 0 };
  const behind = { built: '1a2b3c4d5e6f', commits: 3, source: '/Users/me/projects/codealong', laneId: null, checkedAt: 0 };

  it('offers Switch ahead of Update, and only in a development build', () => {
    expect(heldBuild({ current: '0.5.0', state: 'off', held, behind })).toEqual(held);
    expect(heldBuild({ current: '0.5.0', state: 'off', behind })).toBeNull();
    expect(heldBuild({ current: '0.5.0', state: 'upToDate', checkedAt: 0 })).toBeNull();
    expect(switchWords(held).label).toBe('New build ready · Switch');
    expect(switchWords(held).title).toContain('from 9f8e7d6c and kept it aside');
    expect(switchWords({ ...held, clean: false }).title).toContain('from 9f8e7d6c with uncommitted changes');
  });

  it('says in Settings what waits and what Switch does', () => {
    expect(updateSays({ current: '0.5.0', state: 'off', held, behind }, 0)).toBe('This is a development build. A relaunch built a newer one, from 9f8e7d6c, and kept it aside: Switch quits Codealong and opens it.');
  });
});
