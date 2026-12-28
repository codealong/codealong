import { describe, expect, it } from 'vitest';
import { commentsIn, commentsSaid, plainReview, questionsIn, verdictOf, withLead } from './reviewReply';
import { shownText } from './threadFind';
import replies from './testing/reviewReplies.json';

const REVIEW = 'Two problems.\n\n```review-comments\n[{"path":"b/src/a.rs","line":"12","body":"This panics on `x.y`. Check it first."}]\n```\n\nVerdict: request changes';

// The engine's own test reads the same replies (autoreview.rs `the_windows_read_a_review_as_the_engine_does`),
// so what a reviewer's conversation shows is what Codealong acts on.
it.each(replies)('a review reads as the engine reads it: $reply', ({ reply, verdict, comments }) => {
  expect(verdictOf(reply).verdict).toBe(verdict);
  const block = /```review-comments\n([\s\S]*?)\n```/.exec(reply);
  expect((block && commentsIn(block[1])) ?? []).toEqual(comments);
});

describe('a review’s comments', () => {
  it('are read as the engine reads them', () => {
    expect(commentsIn('[{"path":"b/src/a.rs","line":"12","body":" This panics. "},{"path":"src/b.rs","line":3,"body":"So does this."}]')).toEqual([
      { path: 'src/a.rs', line: 12, body: 'This panics.' },
      { path: 'src/b.rs', line: 3, body: 'So does this.' },
    ]);
    expect(commentsIn('[]')).toEqual([]);
  });

  it('stay as written when one of them doesn’t read', () => {
    for (const json of ['[{"path":"a.rs"}]', '[{"path":"a.rs","line":"","body":"x"}]', '[{"path":"a.rs","line":null,"body":"x"}]', '{"path":"a.rs"}', '[null]', '[{"path":']) expect(commentsIn(json), json).toBeNull();
  });
});

describe('a review’s questions for you', () => {
  const ASKS = '[{"question":"Is five retries right?","options":[{"label":"Keep five"},{"label":"Three","recommended":true}]},{"question":"Ship it?","options":[]}]';

  it('are read each with the answer it would pick', () => {
    expect(questionsIn(ASKS)).toEqual([{ question: 'Is five retries right?', answer: 'Three' }, { question: 'Ship it?', answer: null }]);
    for (const json of ['[{"header":"No words"}]', '{}', '[null]', '[{"question":']) expect(questionsIn(json), json).toBeNull();
  });

  it('are found as they read', () => {
    expect(plainReview(`Fine.\n\n\`\`\`questions-for-you\n${ASKS}\n\`\`\`\n\nVerdict: approve`)).toBe('Fine.\n\nIs five retries right?\nThree\n\nShip it?\n\nApprove');
  });
});

describe('a review’s verdict', () => {
  it('is its last line', () => {
    expect(verdictOf('It holds.\n\nVerdict: approve')).toEqual({ words: 'It holds.\n\n', verdict: 'approve' });
    expect(verdictOf('Verdict: Request changes.\n')).toEqual({ words: '', verdict: 'request changes' });
    // One with words after it stays where it was written.
    expect(verdictOf('Verdict: approve\n\nOne more thing.')).toEqual({ words: 'Verdict: approve\n\nOne more thing.', verdict: null });
    expect(verdictOf('End with a line `Verdict: approve`').verdict).toBeNull();
    expect(verdictOf('Verdict: it depends').verdict).toBeNull();
  });

  it('says how many comments it came with', () => {
    expect([0, 1, 4].map(commentsSaid)).toEqual(['No comments', '1 comment', '4 comments']);
  });
});

describe('a comment’s first sentence', () => {
  it('leads it, in bold', () => {
    expect(withLead('This panics on `x.y` in v1.2 too. Check it first.')).toBe('**This panics on `x.y` in v1.2 too.** Check it first.');
    expect(withLead('This panics.')).toBe('**This panics.**');
    expect(withLead('This panics.\n\nCheck it first.')).toBe('**This panics.**\n\nCheck it first.');
  });

  it('is left as written where it isn’t one', () => {
    for (const body of ['- One. Two.', '**P1** This panics. Check it.', 'See [the guide](https://a.dev/b). It says so.', 'no full stop here', `${'long '.repeat(60)}. End.`]) expect(withLead(body)).toBe(body);
  });
});

it('⌘F reads a review as it shows, not as JSON', () => {
  expect(plainReview(REVIEW)).toBe('Two problems.\n\nsrc/a.rs:12\nThis panics on `x.y`. Check it first.\n\nRequest changes');
  expect(plainReview('Nothing to it.')).toBe('Nothing to it.');
  const shown = shownText({ at: 0, kind: 'agent', text: REVIEW, failed: false, cursor: 0, n: 0 });
  expect(shown).toContain('src/a.rs:12');
  expect(shown).not.toContain('"path"');
});
