// @vitest-environment jsdom
import { afterEach, describe, expect, it } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import { createElement } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { botAskDraftKey, foldBotAsk, selectBotAsk } from '../botConversation';
import { writeDraft } from '../drafts';
import * as fx from '../testing/fixtures';
import type { BotAsk, BotItem } from '../types';
import { BotAskOver } from './BotAsk';

// A bot's open-asks tray over its composer (BotAsk.tsx `BotAskOver`): multi-question stepping,
// several concurrent asks queued below oldest-first, draft preservation across switches,
// answering/dismissing, and minimizing.

let root: Root | null = null;
afterEach(() => {
  act(() => root?.unmount());
  root = null;
  selectBotAsk('b-sec', null);
  foldBotAsk('b-sec', false);
  for (const id of ['ask-1', 'ask-2', 'ask-3', 'at:20']) writeDraft(botAskDraftKey('b-sec', id), '');
});

const ask1: BotAsk = {
  id: 'ask-1',
  at: 1000,
  title: 'Low disk cleanup',
  questions: [
    {
      question: 'Pick caches to clear:',
      header: 'Disk',
      multiSelect: true,
      options: [
        { label: 'Nx cache', description: '8.6 GB' },
        { label: 'Worktrees', description: '26.3 GB', recommended: true },
      ],
    },
  ],
};

const ask2: BotAsk = {
  id: 'ask-2',
  at: 2000,
  title: 'Log triage & infra decisions',
  questions: [
    {
      question: 'Apply worker cap at 8?',
      header: 'Worker cap',
      multiSelect: false,
      options: [
        { label: 'Apply the cap now', description: 'Two-line terraform change', recommended: true },
        { label: 'Leave uncapped', description: 'Keep monitoring' },
      ],
    },
    {
      question: 'Push the cache check PR?',
      header: 'Cache PR',
      multiSelect: false,
      options: [
        { label: 'Push and open PR', description: 'For Wes without [deploy]', recommended: true },
        { label: 'Hold locally', description: 'Keep in worktree' },
      ],
    },
  ],
};

const now = fx.session({ key: 'claude:claude:sec', bot: { id: 'b-sec', slug: 'security', name: 'Security', n: 14, current: true, paused: false } });
const botWith = (asks?: BotAsk[]) => ({ id: 'b-sec', name: 'Security', asks } as unknown as BotItem);

function show(b: BotItem | undefined, session = now, props: { compact?: boolean; keys?: boolean; now?: number } = {}): HTMLElement {
  const host = document.body.appendChild(document.createElement('div'));
  root = createRoot(host);
  act(() => root!.render(createElement(BotAskOver, { bot: b, session, now: props.now ?? 5000, compact: props.compact, keys: props.keys })));
  return host;
}

describe('a bot’s open-asks tray over its composer', () => {
  it('shows only while open asks exist and the session is the bot’s current one', () => {
    expect(show(botWith([ask1])).querySelector('.ca-botask-tray')?.textContent).toContain('Low disk cleanup');
    act(() => root?.unmount());
    expect(show(botWith([])).querySelector('.ca-botask-tray')).toBeNull();
    act(() => root?.unmount());
    expect(show(botWith([ask1]), { ...now, bot: { ...now.bot!, current: false } }).querySelector('.ca-botask-tray')).toBeNull();
  });

  it('queues additional open asks oldest-first below the active ask, keeps draft picks across switches, and submits structured answers', async () => {
    const host = show(botWith([ask1, ask2]));
    // Oldest ask (ask1) opens by default; ask2 sits in the queue below.
    expect(host.querySelector('.ca-botask-title')?.textContent).toBe('Low disk cleanup');
    const qrows = host.querySelectorAll<HTMLButtonElement>('.ca-botask-qrow');
    expect(qrows).toHaveLength(1);
    expect(qrows[0].textContent).toContain('Log triage & infra decisions');
    expect(qrows[0].textContent).toContain('2 questions');

    // Switch to ask2, pick question 1 (auto-advances to step 2), then switch back to ask1.
    act(() => qrows[0].click());
    expect(host.querySelector('.ca-botask-title')?.textContent).toBe('Log triage & infra decisions');
    // Recommended badge renders quietly beside the recommended option.
    expect(host.querySelector('.ca-question-rec')?.textContent).toBe('Recommended');
    const choices = host.querySelectorAll<HTMLButtonElement>('.ca-question-choice');
    act(() => choices[0].click());
    // Step 1 picked -> auto-advanced to Step 2 ("Push the cache check PR?").
    expect(host.querySelector('.ca-approval-label')?.textContent).toContain('Push the cache check PR?');

    // Switch back to ask1: ask2's queued row shows "1 of 2 answered".
    const backRow = host.querySelector<HTMLButtonElement>('.ca-botask-qrow')!;
    expect(backRow.textContent).toContain('Low disk cleanup');
    act(() => backRow.click());
    expect(host.querySelector('.ca-botask-qrow-what.is-begun')?.textContent).toBe('1 of 2 answered');

    // Switch back to ask2, finish step 2, and submit Answer.
    act(() => host.querySelector<HTMLButtonElement>('.ca-botask-qrow')!.click());
    const step2Choices = host.querySelectorAll<HTMLButtonElement>('.ca-question-choice');
    act(() => step2Choices[0].click());
    const answerBtn = [...host.querySelectorAll<HTMLButtonElement>('.ca-composer-foot button')].find((b) => b.textContent?.includes('Answer'))!;
    expect(answerBtn.disabled).toBe(false);
    act(() => answerBtn.click());
    await settle();

    expect(engine.sent('bot_op')).toEqual([
      {
        op: {
          op: 'answer',
          id: 'b-sec',
          ask_id: 'ask-2',
          at: 2000,
          answers: {
            'Apply worker cap at 8?': ['Apply the cap now'],
            'Push the cache check PR?': ['Push and open PR'],
          },
        },
        face: null,
      },
    ]);
    // Ask 2 optimistically closes and Ask 1 comes up immediately.
    expect(host.querySelector('.ca-botask-title')?.textContent).toBe('Low disk cleanup');
    expect(host.querySelector('.ca-botask-queue')).toBeNull();
  });

  it('dismisses an open ask via dismiss-ask and minimizes to a single line', async () => {
    const host = show(botWith([ask1, ask2]));
    // Minimize tray.
    act(() => host.querySelector<HTMLButtonElement>('.ca-approval-fold')!.click());
    expect(host.querySelector('.ca-botask-tray.is-folded')?.textContent).toContain('+1 more ask');
    // Re-open tray.
    act(() => host.querySelector<HTMLButtonElement>('.ca-approval-folded')!.click());
    expect(host.querySelector('.ca-botask-tray.is-folded')).toBeNull();

    // Dismiss ask1.
    const dismissBtn = [...host.querySelectorAll<HTMLButtonElement>('.ca-composer-foot button')].find((b) => b.textContent?.trim() === 'Dismiss')!;
    act(() => dismissBtn.click());
    await settle();
    expect(engine.sent('bot_op')).toEqual([{ op: { op: 'dismiss-ask', id: 'b-sec', ask_id: 'ask-1', at: 1000 }, face: null }]);
    expect(host.querySelector('.ca-botask-title')?.textContent).toBe('Log triage & infra decisions');
  });
});
