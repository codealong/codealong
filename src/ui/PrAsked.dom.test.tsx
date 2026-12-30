// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createRoot, type Root } from 'react-dom/client';
import { act, engine, settle } from '../testing/dom';
import * as fx from '../testing/fixtures';
import type { BotItem, PrItem, PrQuestion } from '../types';
import { PrBoxView, usePrBox, type PrBox } from './PrBox';
import { PrStrip } from './PrStrip';
import { prActions } from './PrStrip';

const question = (text: string, header: string, labels: string[]): PrQuestion => ({
  question: { question: text, header, options: labels.map((label, i) => ({ label, recommended: i === 0 || undefined })) },
  replies: labels.map((l) => `${l}, please.`),
  since: 0,
});
const ASKED = { count: 2, at: fx.NOW, agent: 'Claude Code, opus', questions: [question('How many retries?', 'Retries', ['Three', 'Five']), question('Ship it now?', 'Freeze', ['Yes', 'Wait'])] };

let root: Root | null = null;
afterEach(() => {
  act(() => root?.unmount());
  root = null;
  document.body.replaceChildren();
  localStorage.clear();
});

/** A PR's head and box as a card's window has them, whose keys work from anywhere in it. */
async function card(over: Partial<PrItem>, bots: BotItem[] = []) {
  engine.answer('pr_draft', { draft: null });
  engine.answer('review_pr', { draft: null });
  engine.answer('answer_pr', () => undefined);
  engine.answer('settle_pr_questions', () => undefined);
  engine.answer('bot_op', () => ({}));
  const pr = fx.prItem({ reviewRequested: true, headOid: 'c0ffee1', asked: ASKED, ...over });
  const now: { box: PrBox | null } = { box: null };
  const report = { error: vi.fn(), info: vi.fn() };
  function Host() {
    const box = usePrBox(pr, { report, usage: [], now: fx.NOW, bots });
    now.box = box;
    return (
      <>
        <PrStrip pr={pr} actions={prActions(pr, box, { report, lanes: [], usage: [], now: fx.NOW })} hotkeys={{}} asksFirst={box.asked.first} head={{ mark: null, name: pr.title }} />
        <PrBoxView pr={pr} box={box} keys={{ approve: '⌘⏎', comment: '⌥⌘⏎' }} onShow={() => {}} />
      </>
    );
  }
  const el = document.body.appendChild(document.createElement('div'));
  root = createRoot(el);
  act(() => root?.render(<Host />));
  await settle();
  const button = (label: string) => [...el.querySelectorAll('button')].find((b) => b.textContent?.startsWith(label));
  return {
    el,
    now,
    report,
    filled: () => [...el.querySelectorAll('.ca-btn--primary')].map((b) => b.textContent?.replace(/[⌘⏎⌥]/g, '')),
    pick: async (label: string) => {
      act(() => [...el.querySelectorAll<HTMLButtonElement>('.ca-question-choice')].find((b) => b.textContent?.includes(label))?.click());
      await settle();
    },
    press: async (label: string) => {
      act(() => button(label)?.click());
      await settle();
    },
    key: async (on: EventTarget = window) => {
      act(() => void on.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', metaKey: true, bubbles: true, cancelable: true })));
      await settle();
    },
  };
}

describe('what a PR asks you, over its box', () => {
  it('posts your picks as one comment, shown first, and hands ⌘⏎ back to Approve', async () => {
    const c = await card({ key: 'northwind/shop#1' });
    expect(c.filled()).toEqual(['Next']);
    await c.pick('Three');
    await c.pick('Wait');
    const reply = '- **Retries:** Three, please.\n- **Freeze:** Wait, please.';
    expect(c.el.querySelector('.ca-prasked-reply')?.textContent).toContain('Three, please.');
    expect(c.filled()).toEqual(['Post reply']);
    await c.key();
    expect(engine.sent('answer_pr')).toEqual([{ pr: 'northwind/shop#1', answers: { 'How many retries?': 'Three', 'Ship it now?': 'Wait' }, text: reply }]);
    expect(engine.sent('review_pr')).toEqual([]);
    expect(c.el.querySelector('.ca-prasked')).toBeNull();
    expect(c.filled()).toEqual(['Approve']);
    await c.key();
    expect(engine.sent('review_pr')).toMatchObject([{ verdict: 'approve' }]);
  });

  it('approves with your picks as the review’s text, ahead of what’s written, and puts them away', async () => {
    const c = await card({ key: 'northwind/shop#7' });
    expect(c.el.textContent).not.toContain('Approve with reply');
    await c.pick('Three');
    await c.pick('Yes');
    act(() => c.now.box?.setReviewText('Thanks for the numbers.'));
    await c.press('Approve with reply');
    expect(engine.sent('review_pr')).toMatchObject([{ verdict: 'approve', body: '- **Retries:** Three, please.\n- **Freeze:** Yes, please.\n\nThanks for the numbers.' }]);
    expect(engine.sent('settle_pr_questions')).toEqual([{ pr: 'northwind/shop#7', questions: ['How many retries?', 'Ship it now?'], answers: { 'How many retries?': 'Three', 'Ship it now?': 'Yes' } }]);
    expect(engine.sent('answer_pr')).toEqual([]);
    expect(c.el.querySelector('.ca-prasked')).toBeNull();
  });

  it('keeps them and your picks when GitHub refuses the approval', async () => {
    const c = await card({ key: 'northwind/shop#8' });
    engine.answer('review_pr', () => {
      throw new Error('GitHub didn’t answer.');
    });
    await c.pick('Five');
    await c.pick('Wait');
    await c.press('Approve with reply');
    expect(engine.sent('settle_pr_questions')).toEqual([]);
    expect(c.el.querySelector('.ca-prasked-reply')?.textContent).toContain('Five, please.');
    expect(c.el.textContent).toContain('Approve with reply');
  });

  it('keeps your picks as you go to another PR and back, by their questions’ words', async () => {
    const c = await card({ key: 'northwind/shop#10' });
    await c.pick('Five');
    act(() => root?.unmount());
    root = null;
    // A later review asks one of them again, and another in place of the other.
    const back = await card({ key: 'northwind/shop#10', asked: { ...ASKED, questions: [question('Who owns the queue?', 'Owner', ['Ana', 'Ken']), ASKED.questions[0]] } });
    await back.pick('Ana');
    expect(back.el.querySelector('.ca-prasked-reply')?.textContent).toContain('Five, please.');
  });

  it('never leaves them answered by an approval without a word', async () => {
    const c = await card({ key: 'northwind/shop#9' });
    await c.pick('Three');
    await c.press('Approve');
    expect(engine.sent('review_pr')).toMatchObject([{ verdict: 'approve', body: '' }]);
    expect(engine.sent('settle_pr_questions')).toEqual([]);
    expect(c.el.querySelector('.ca-prasked')).not.toBeNull();
  });

  it('never approves by ⌘⏎ while a question waits, but does by a click', async () => {
    const c = await card({ key: 'northwind/shop#2' });
    await c.key();
    await c.key();
    expect(engine.sent('review_pr')).toEqual([]);
    const box = c.el.querySelector('textarea')!;
    act(() => c.now.box?.setReviewText('Looks right.'));
    await c.key(box);
    expect(engine.sent('review_pr')).toEqual([]);
    expect(c.el.querySelector('.ca-prreview-box .ca-composer-note')?.textContent).toContain('The questions above still wait');
    await c.press('Approve');
    expect(engine.sent('review_pr')).toMatchObject([{ verdict: 'approve', body: 'Looks right.' }]);
  });

  it('puts the reply in the box to change, where Comment posts what you make of it', async () => {
    const c = await card({ key: 'northwind/shop#3', asked: { ...ASKED, count: 1, questions: [ASKED.questions[0]] } });
    await c.pick('Five');
    await c.press('Edit');
    expect(c.el.querySelector('textarea')?.value).toBe('Five, please.');
    expect(c.filled()).toEqual(['Comment']);
    await c.press('Comment');
    expect(engine.sent('answer_pr')).toEqual([]);
    // Once, though the picks it was made of were every one there was.
    expect(engine.sent('review_pr')).toMatchObject([{ verdict: 'comment', body: 'Five, please.' }]);
    expect(engine.sent('settle_pr_questions')).toHaveLength(1);
  });

  it('puts the questions away without a word, and has them back with why when it can’t', async () => {
    const c = await card({ key: 'northwind/shop#4' });
    engine.answer('settle_pr_questions', () => {
      throw new Error('The file is locked.');
    });
    await c.press('Dismiss');
    expect(c.el.querySelector('.ca-prasked .ca-composer-note')?.textContent).toBe('The file is locked.');
    engine.answer('settle_pr_questions', () => undefined);
    await c.press('Dismiss');
    expect(c.el.querySelector('.ca-prasked')).toBeNull();
    expect(engine.sent('answer_pr')).toEqual([]);
  });

  it('shows a bot’s own card about it instead, with ⌘⏎ its key', async () => {
    const ask = { id: 'ask-1', at: fx.NOW, title: 'Two decisions', about: ['https://github.com/northwind/shop/pull/5'], questions: [ASKED.questions[0].question] };
    const other = { ...ask, id: 'ask-2', title: 'Something else', about: ['northwind/shop#50'] };
    const bot = { id: 'b-1', slug: 'triage', name: 'Triage', asks: [ask, other] } as unknown as BotItem;
    const c = await card({ key: 'northwind/shop#5', asked: { count: 1, at: fx.NOW, bot: { id: 'b-1', name: 'Triage' } } }, [bot]);
    expect(c.el.querySelector('.ca-botask-title')?.textContent).toBe('Triage: Two decisions');
    expect(c.el.textContent).not.toContain('Something else');
    await c.pick('Three');
    await c.key();
    expect(engine.sent('bot_op')).toMatchObject([{ op: { op: 'answer', id: 'b-1', ask_id: 'ask-1', answers: { 'How many retries?': ['Three'] } } }]);
    expect(engine.sent('review_pr')).toEqual([]);
  });

  describe('from a teammate’s agent', () => {
    const from = { id: 'm-1', name: 'Triage, Sam’s bot', project: 'Northwind', by: '2026-09-22' };
    const teamAsk = (over: object = {}) => ({ id: 'm-1', project: 'Northwind', from: 'Sam', bot: 'Triage', text: '2 questions: Retries, Freeze', at: fx.NOW, card: { questions: ASKED.questions }, ...over });

    it('says who asks and by when, and sends them what you picked', async () => {
      const c = await card({ key: 'northwind/shop#20', reviewRequested: false, asked: { ...ASKED, agent: undefined, from }, teamAsks: [teamAsk()] });
      expect(c.el.querySelector('.ca-botask-title')?.textContent).toBe('Triage, Sam’s bot asks you 2 questions');
      expect(c.el.querySelector('.ca-prasked-due')?.textContent).toMatch(/^Due /);
      expect(c.el.querySelector('.ca-teamask')).toBeNull();
      await c.pick('Five');
      await c.pick('Yes');
      await c.key();
      expect(engine.sent('answer_pr')).toMatchObject([{ answers: { 'How many retries?': 'Five', 'Ship it now?': 'Yes' } }]);
    });

    it('tells them your own words are on the PR where that’s how you answered', async () => {
      const c = await card({ key: 'northwind/shop#21', asked: { ...ASKED, agent: undefined, from }, teamAsks: [teamAsk()] });
      act(() => c.now.box?.setReviewText('Neither: ask Ana.'));
      await c.press('Comment');
      expect(engine.sent('settle_pr_questions')).toEqual([{ pr: 'northwind/shop#21', questions: ['How many retries?', 'Ship it now?'], answers: {} }]);
    });
  });

  it('says which bot has them, with the reviewer’s a click away, and leaves Approve its key', async () => {
    const c = await card({ key: 'northwind/shop#6', asked: { ...ASKED, bot: { id: 'b-1', name: 'Triage', preparing: true } } });
    expect(c.el.querySelector('.ca-prasked-preparing')?.textContent).toContain('Triage is getting answers ready');
    expect(c.filled()).toEqual(['Approve']);
    await c.press('See the reviewer’s');
    expect(c.el.querySelector('.ca-prasked-preparing')).toBeNull();
    expect(c.filled()).toEqual(['Next']);
  });
});
