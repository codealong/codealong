import { describe, expect, it } from 'vitest';
import { allStaleNote, archiveButton, archiveSessionState, archiveTerms, pickedArchive } from './botArchive';
import type { AskArchive } from './types';

describe('bot archive ask words and live status checks', () => {
  it('says a worktree may go only of the sessions it is true of', () => {
    const inMain = { key: 'claude:claude:main', title: 'Main' };
    const otter = { key: 'claude:claude:otter', title: 'Otter', worktree: true };
    const kestrel = { key: 'claude:claude:kestrel', title: 'Kestrel', worktree: true };
    const stay = 'Conversations stay on disk to unarchive.';
    const one = 'At your click, Codealong archives this session if still idle and unchanged.';
    const several = 'At your click, Codealong archives checked sessions if still idle and unchanged.';
    expect(archiveTerms([inMain], false)).toBe(`${one} ${stay}`);
    expect(archiveTerms([otter], false)).toBe(`${one} Its worktree is removed only if nothing in it would be lost. ${stay}`);
    expect(archiveTerms([inMain, inMain], true)).toBe(`${several} ${stay}`);
    expect(archiveTerms([inMain, otter], true)).toBe(`${several} The worktree of “Otter” is removed only if nothing in it would be lost. ${stay}`);
    // One checked of several is named, and none checked says nothing of one.
    expect(archiveTerms([otter], true)).toBe(`${several} The worktree of “Otter” is removed only if nothing in it would be lost. ${stay}`);
    expect(archiveTerms([], true)).toBe(`${several} ${stay}`);
    expect(archiveTerms([inMain, otter, kestrel], true)).toBe(`${several} 2 of them have a worktree made for them, each removed only if nothing in it would be lost. ${stay}`);
    expect(archiveTerms([otter, kestrel], true)).toBe(`${several} Each one’s worktree is removed only if nothing in it would be lost. ${stay}`);
  });

  it('detects when an offered session is no longer idle and unchanged', () => {
    const item = { at: 1000 };
    const idle = { archived: false, status: 'idle' as const, lastActivity: 1000, stalledSince: null };
    expect(archiveSessionState(item, idle)).toBeNull();
    expect(archiveSessionState(item, null)).toBeNull();
    expect(archiveSessionState(item, { ...idle, archived: true })).toBe('Archived already');
    expect(archiveSessionState(item, { ...idle, status: 'working' })).toBe('Working now');
    expect(archiveSessionState(item, { ...idle, status: 'needs' })).toBe('Waiting on you');
    expect(archiveSessionState(item, { ...idle, status: 'unread' })).toBe('Has an unread reply');
    expect(archiveSessionState(item, { ...idle, background: 'npm run dev' })).toBe('Running a command');
    expect(archiveSessionState(item, { ...idle, snoozedUntil: 5000 })).toBe('Snoozed');
    expect(archiveSessionState(item, { ...idle, aside: 5000 })).toBe('Held back');
    expect(archiveSessionState(item, { ...idle, queuedAt: 1000 })).toBe('Has a queued message');
    expect(archiveSessionState(item, { ...idle, lastActivity: 2000 })).toBe('Active since it asked');
  });

  it('words the button, stale summary, terms, and answered-pick detection cleanly', () => {
    expect(archiveButton(1, 1)).toBe('Archive session');
    expect(archiveButton(3, 3)).toBe('Archive 3 sessions');
    expect(archiveButton(2, 3)).toBe('Archive 2 of 3 sessions');
    expect(archiveButton(0, 3)).toBe('Select sessions to archive');

    expect(allStaleNote([null, 'Archived already'])).toBeNull();
    expect(allStaleNote(['Archived already'])).toBe('This session has been archived already.');
    expect(allStaleNote(['Archived already', 'Archived already'])).toBe('All of these sessions have been archived already.');
    expect(allStaleNote(['Active since it asked'])).toBe('Active since it asked: nothing left to archive.');
    expect(allStaleNote(['Archived already', 'Working now'])).toBe('None of these sessions are still idle and unchanged.');

    const a: AskArchive = { option: 'Archive ready sessions', sessions: [{ key: 'claude:claude:s1', title: 'Cleanup', at: 1000 }] };
    expect(pickedArchive(a, ['Archive ready sessions'])).toBe(true);
    expect(pickedArchive(a, ['Keep open'])).toBe(false);
    expect(pickedArchive(null, ['Archive ready sessions'])).toBe(false);
  });
});
