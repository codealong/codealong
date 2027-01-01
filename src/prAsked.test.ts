import { describe, expect, it } from 'vitest';
import { askedReply } from './prAsked';
import type { PrQuestion } from './types';

const question = (text: string, header: string, options: [string, string][]): PrQuestion => ({
  question: { question: text, header, options: options.map(([label]) => ({ label })) },
  replies: options.map(([, reply]) => reply),
  since: 0,
});
const RETRIES = question('Is five retries right?', 'Retries', [['Keep five', 'Five is right: the queue absorbs it.'], ['Three', 'Please make it three.\n\nThe provider backs off after that.']]);
const FREEZE = question('Ship before the freeze?', 'Freeze', [['Yes', 'Ship it before the freeze.']]);

describe('the comment your picks make', () => {
  it('is the reply alone to one question, and a list under their names to several', () => {
    expect(askedReply([RETRIES], { 'Is five retries right?': 'Keep five' })).toBe('Five is right: the queue absorbs it.');
    expect(askedReply([RETRIES, FREEZE], { 'Is five retries right?': 'Three', 'Ship before the freeze?': 'Yes' })).toBe(
      '- **Retries:** Please make it three.\n\n  The provider backs off after that.\n- **Freeze:** Ship it before the freeze.',
    );
  });

  it('has your own words as you wrote them, and nothing for what you left', () => {
    expect(askedReply([RETRIES, FREEZE], { 'Is five retries right?': 'Ask Ana, it’s hers.' })).toBe('- **Retries:** Ask Ana, it’s hers.');
    expect(askedReply([RETRIES], {})).toBe('');
  });
});
