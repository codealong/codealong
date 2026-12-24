import { describe, expect, it } from 'vitest';
import type { Removal } from '../api';
import * as fx from '../testing/fixtures';
import { cleanedSummary, cleanedWrong } from './CleanUpDialog';

const gone = (message: string, noted = false): Removal => ({ removed: true, message, steps: [], noted });

describe('cleanedSummary', () => {
  const a = fx.lane({ id: '/r/a' });
  const b = fx.lane({ id: '/r/b' });

  it('says what was done to one in its own words', () => {
    expect(cleanedSummary([a], [gone('Removed the worktree a and its branch, a.')])).toBe('Removed the worktree a and its branch, a.');
  });

  it('counts several, and says what didn’t go as asked for any that went', () => {
    expect(cleanedSummary([a, b], [gone('Removed the worktree a.'), gone('Removed the worktree b.')])).toBe('Removed 2 worktrees.');
    const half = 'Removed the worktree b through the repo’s WorktreeRemove hook, which failed, though: port 3000 still taken.';
    expect(cleanedSummary([a, b], [gone('Removed the worktree a.'), gone(half, true)])).toBe(`Removed 2 worktrees. ${half}`);
  });

  it('says nothing when none went', () => {
    expect(cleanedSummary([a, b], [{ removed: false, message: 'a stays: 1 uncommitted file.', steps: [] }, null])).toBe('');
  });

  it('says something went wrong only of one that went partly, or the only one still there', () => {
    expect(cleanedWrong([gone('Removed the worktree a.'), gone('Removed the worktree b.')])).toBe(false);
    expect(cleanedWrong([gone('Removed the worktree a.'), gone('Removed the worktree b, whose teardown failed.', true)])).toBe(true);
    const stays = { ...gone('a stays: 1 uncommitted file.'), removed: false };
    expect(cleanedWrong([stays])).toBe(true);
    // The dialog stays up on the one of several that didn't go.
    expect(cleanedWrong([gone('Removed the worktree b.'), stays])).toBe(false);
  });
});
