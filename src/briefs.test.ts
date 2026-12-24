import { describe, expect, it } from 'vitest';
import { briefOf } from './briefs';
import type { TranscriptItem } from './types';

const you = (text: string, more: Partial<TranscriptItem> = {}): TranscriptItem => ({ at: 0, kind: 'you', text, failed: false, cursor: 0, n: 0, ...more });
// As autoreview/format.rs `first_prompt` writes one.
const REVIEW =
  'Review pull request #7 in acme/web, “Keep “quoted” titles (whole)” (https://github.com/acme/web/pull/7), by gwen: it merges teams into main, and is at commit 1a2b3c4. Codealong started you to review it.\n\nIts description, reviews, comments and changed files are in [pr-7.md](files/a/pr-7.md), and its whole diff is in [pr-7.diff](files/b/pr-7.diff). See [pr-7.md](files/a/pr-7.md).';
const PARENT = 'claude:claude:parent';

describe('briefOf', () => {
  it('is Codealong’s for its review of a PR, with the PR and its files', () => {
    expect(briefOf({ helper: { pr: 'acme/web#7' } }, you(REVIEW))).toEqual({
      by: 'codealong',
      pr: { number: 7, title: 'Keep “quoted” titles (whole)', url: 'https://github.com/acme/web/pull/7' },
      files: ['[pr-7.md](files/a/pr-7.md)', '[pr-7.diff](files/b/pr-7.diff)'],
    });
    // A title that has a link after a quote itself.
    const linked = briefOf({ helper: { pr: 'acme/web#7' } }, you(REVIEW.replace('Keep “quoted” titles (whole)', 'See “queue” (https://github.com/acme/web/pull/2) for more')));
    expect(linked).toMatchObject({ pr: { number: 7, title: 'See “queue” (https://github.com/acme/web/pull/2) for more', url: 'https://github.com/acme/web/pull/7' } });
    // One it can't read is a prompt, as before.
    expect(briefOf({ helper: { pr: 'acme/web#7' } }, you('Look at #7.'))).toBeNull();
  });

  it('is the session’s that started it, a helper of its or not', () => {
    expect(briefOf({ helper: { parent: PARENT }, origin: { key: PARENT, how: 'started' } }, you('Check the diff.'))).toEqual({ by: 'session', key: PARENT });
    // Put under a bot since, it's still the brief of the session that wrote it.
    expect(briefOf({ helper: { parent: 'bot:b-1' }, origin: { key: PARENT, how: 'started' } }, you('Check the diff.'))).toEqual({ by: 'session', key: PARENT });
    expect(briefOf({ origin: { key: PARENT, how: 'started' } }, you('Take the API.'))).toEqual({ by: 'session', key: PARENT });
  });

  it('is no one’s but yours elsewhere', () => {
    expect(briefOf({}, you(REVIEW))).toBeNull();
    expect(briefOf({ origin: { key: PARENT, how: 'fork' } }, you('Go on.'))).toBeNull();
    // One you started, then put under a bot.
    expect(briefOf({ helper: { parent: 'bot:b-1' } }, you('Look into the lag.'))).toBeNull();
    const helper = { origin: { key: PARENT, how: 'started' as const } };
    expect(briefOf(helper, undefined)).toBeNull();
    expect(briefOf(helper, { ...you('On it.'), kind: 'agent' })).toBeNull();
    expect(briefOf(helper, you('ls', { input: 'ls' }))).toBeNull();
    expect(briefOf(helper, you('Check it.', { withdrawn: true }))).toBeNull();
  });
});
