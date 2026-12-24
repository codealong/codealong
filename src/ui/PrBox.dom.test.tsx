// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { createRoot } from 'react-dom/client';
import { act, engine, settle } from '../testing/dom';
import * as fx from '../testing/fixtures';
import type { PrItem, TeamAsk } from '../types';
import { PrBoxView, usePrBox, type PrBox } from './PrBox';

const DRAFT = 'Five is on purpose.';
const ask: TeamAsk = { id: 'q1', project: 'Northwind', from: 'Sam', text: 'Is five retries right?', at: fx.NOW - 60_000, draft: { bot: 'b-1', name: 'Triage', at: fx.NOW, text: DRAFT } };

/** A PR's box as a window has it, its reads of GitHub answered with nothing. */
async function box(over: Partial<PrItem>) {
  engine.answer('pr_draft', { draft: null });
  engine.answer('review_pr', { draft: null });
  engine.answer('team_ask_reply', () => undefined);
  const now: { box: PrBox | null } = { box: null };
  const pr = fx.prItem({ teamAsks: [ask], ...over });
  function Host() {
    now.box = usePrBox(pr, { report: { error: vi.fn(), info: vi.fn() }, usage: [], now: fx.NOW });
    return <PrBoxView pr={pr} box={now.box} keys={{ approve: '⌘⏎', comment: '⌥⌘⏎' }} onShow={() => {}} />;
  }
  const el = document.body.appendChild(document.createElement('div'));
  act(() => createRoot(el).render(<Host />));
  await settle();
  const filled = () => [...el.querySelectorAll('.ca-btn--primary')].map((b) => b.textContent);
  const press = async (label: string) => {
    act(() => [...el.querySelectorAll('button')].find((b) => b.textContent === label)?.click());
    await settle();
  };
  const comment = async () => {
    act(() => now.box?.review('comment'));
    await settle();
  };
  return { el, now, filled, press, comment, note: () => el.querySelector('.ca-composer-note')?.textContent };
}

describe('a PR’s box with a bot’s draft of a reply over it', () => {
  it('has Post reply as the one filled button, which Comment’s key presses with nothing written', async () => {
    const b = await box({ key: 'northwind/shop#1' });
    expect(b.filled()).toEqual(['Post reply']);
    expect(b.note()).toContain('⌥⌘⏎ posts the draft reply');
    await b.comment();
    expect(engine.sent('team_ask_reply')).toEqual([{ id: 'q1', pr: 'northwind/shop#1', text: DRAFT }]);
    expect(engine.sent('review_pr')).toEqual([]);
  });

  it('posts what you make of the draft instead, once it’s in the box', async () => {
    const b = await box({ key: 'northwind/shop#2' });
    await b.press('Edit');
    expect(b.el.querySelector('textarea')?.value).toBe(DRAFT);
    expect(b.filled()).toEqual(['Comment']);
    act(() => b.now.box?.setReviewText(`${DRAFT} See retry.rs.`));
    await b.comment();
    expect(engine.sent('team_ask_reply')).toEqual([]);
    expect(engine.sent('review_pr')).toMatchObject([{ verdict: 'comment', body: `${DRAFT} See retry.rs.` }]);
  });

  it('asks for your words where the bot has none', async () => {
    const b = await box({ key: 'northwind/shop#3', teamAsks: [{ ...ask, draft: { ...ask.draft!, text: undefined, holds: true } }] });
    expect(b.filled()).toEqual(['Comment']);
    await b.comment();
    expect(b.note()).toBe('Write the comment first.');
    expect(engine.sent('team_ask_reply')).toEqual([]);
  });

  it('leaves the filled button to your agent’s verdict', async () => {
    const autoReview = { stage: 'kept' as const, head: 'c0ffee1', at: 0, rounds: 1, suggests: 'comment' as const };
    const b = await box({ key: 'northwind/shop#4', headOid: 'c0ffee1', reviewRequested: true, autoReview });
    expect(b.now.box?.agents).toBe('comment');
    expect(b.now.box?.reply).toBeNull();
    expect(b.filled()).toEqual(['Comment']);
  });
});
