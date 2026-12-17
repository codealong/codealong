import { describe, expect, it } from 'vitest';
import { mergeButton, mergeTerms, mergeWhat, mergeWorking, pickedMerge, staleOf } from './botMerge';
import type { AskMerge } from './types';

// The words a bot's merge choice says of itself (botMerge.ts): Codealong's, from what GitHub said
// as the bot asked, never the bot's label alone.

const HEAD = '1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d';
const squash: AskMerge = { option: 'Continue', repo: 'northwind/web', number: 12, title: 'Add teams', head: HEAD, method: 'squash' };
const queued: AskMerge = { ...squash, method: null, queue: true };

describe('a bot’s merge choice in Codealong’s words', () => {
  it('names the PR, the commit and how it merges, whatever the bot called the choice', () => {
    expect(mergeButton(squash)).toBe('Squash and merge #12');
    expect(mergeButton({ ...squash, method: 'merge' })).toBe('Merge #12');
    expect(mergeButton({ ...squash, method: 'rebase' })).toBe('Rebase and merge #12');
    expect(mergeWhat(squash)).toBe('northwind/web#12 at 1a2b3c4 · Squash and merge');
    expect(mergeWhat({ ...squash, method: 'merge' })).toBe('northwind/web#12 at 1a2b3c4 · Create a merge commit');
    expect(mergeWorking(squash)).toBe('Merging…');
    expect(mergeTerms(squash)).toBe("At your click, under your GitHub sign-in, if it's at that commit, still approved, and its required checks passed.");
    expect(mergeTerms({ ...squash, noReview: true })).toContain('no review needed here');
  });

  it('says the queue where the base merges through one', () => {
    expect(mergeButton(queued)).toBe('Add #12 to the merge queue');
    expect(mergeWhat(queued)).toBe('northwind/web#12 at 1a2b3c4 · Through its merge queue');
    expect(mergeWorking(queued)).toBe('Adding to the queue…');
    expect(mergeTerms(queued)).toContain('the queue runs them again');
  });

  it('says so in place of its button once the PR merged, closed or moved on', () => {
    expect(staleOf(squash, null)).toBeNull();
    expect(staleOf(squash, { state: 'OPEN', head: HEAD.toUpperCase() })).toBeNull();
    expect(staleOf(squash, { state: 'MERGED', head: HEAD })).toBe('#12 has merged since it asked.');
    expect(staleOf(squash, { state: 'CLOSED', head: HEAD })).toBe('#12 was closed since it asked.');
    expect(staleOf(squash, { state: 'OPEN', head: '9f8e7d6c5b' })).toBe('#12 has moved on to 9f8e7d6 since it asked at 1a2b3c4.');
  });

  it('tells an answer that picked the merge from one that didn’t', () => {
    expect(pickedMerge(squash, ['Continue'])).toBe(true);
    expect(pickedMerge(squash, ['Wait'])).toBe(false);
    expect(pickedMerge(null, ['Continue'])).toBe(false);
  });
});
