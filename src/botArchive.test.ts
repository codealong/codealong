import { describe, expect, it } from 'vitest';
import { allStaleNote, archiveButton, archiveSessionState, archiveTerms, pickedArchive } from './botArchive';
import type { AskArchive } from './types';

describe('bot archive ask words and live status checks', () => {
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

    expect(archiveTerms(1)).toContain('this session');
    expect(archiveTerms(2)).toContain('checked sessions');

    const a: AskArchive = { option: 'Archive ready sessions', sessions: [{ key: 'claude:claude:s1', title: 'Cleanup', at: 1000 }] };
    expect(pickedArchive(a, ['Archive ready sessions'])).toBe(true);
    expect(pickedArchive(a, ['Keep open'])).toBe(false);
    expect(pickedArchive(null, ['Archive ready sessions'])).toBe(false);
  });
});
