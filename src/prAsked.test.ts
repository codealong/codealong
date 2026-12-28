import { describe, expect, it } from 'vitest';
import { askedReply, askingBot } from './prAsked';
import type { BotItem, PrQuestion } from './types';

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

describe('the bot that asks you about a PR', () => {
  const ask = (id: string, about: string[], title = '') => ({ id, at: 1, title, about, questions: [RETRIES.question] });
  const bot = (asks: ReturnType<typeof ask>[]) => ({ id: 'b-1', name: 'Triage', asks }) as unknown as BotItem;
  const pr = (preparing?: boolean) => ({ key: 'Northwind/shop#12', asked: { count: 1, at: 1, questions: [], bot: { id: 'b-1', name: 'Triage', preparing } } });

  it('has only its cards about that PR, each saying whose it is', () => {
    const asks = [ask('a', ['https://github.com/northwind/shop/pull/12#issuecomment-1'], 'Rate the gap'), ask('b', ['northwind/shop#12', 'northwind/atlas#3']), ask('c', ['northwind/shop#120', 't-1'])];
    expect(askingBot(pr(), [bot(asks)])?.asks?.map((a) => [a.id, a.title, a.about])).toEqual([['a', 'Triage: Rate the gap', []], ['b', '', ['northwind/atlas#3']]]);
  });

  it('is nobody while it’s still to ask, or once its cards are answered', () => {
    expect(askingBot(pr(true), [bot([ask('a', ['northwind/shop#12'])])])).toBeNull();
    expect(askingBot(pr(), [bot([])])).toBeNull();
    expect(askingBot(pr(), undefined)).toBeNull();
  });
});
