// @vitest-environment jsdom
import { afterEach, describe, expect, it } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import { createElement } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { botAskDraftKey, foldBotAsk, selectBotAsk } from '../botConversation';
import { writeDraft } from '../drafts';
import * as fx from '../testing/fixtures';
import type { BotAsk, BotItem, Session } from '../types';
import { BotAskOver } from './BotAsk';
import { BotPanel } from './BotFace';
import { Reply } from './SessionReply';

// A panel's head (PanelHead.tsx) measures its line with ResizeObserver, which jsdom omits.
if (typeof globalThis.ResizeObserver === 'undefined') {
  globalThis.ResizeObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
}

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

function show(b: BotItem | undefined, session = now, props: { compact?: boolean; keys?: boolean; now?: number; advance?: { onDone: (done: string) => void; hasNext: boolean; promptsAdvance: boolean } } = {}): HTMLElement {
  const host = document.body.appendChild(document.createElement('div'));
  root = createRoot(host);
  act(() => root!.render(createElement(BotAskOver, { bot: b, session, now: props.now ?? 5000, compact: props.compact, keys: props.keys, advance: props.advance })));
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

    // Switch to ask2, pick question 1 (auto-advances to blank step 2): Answer must stay disabled
    // until every question in the ask has an answer, and ⌘⏎ must not submit incomplete answers.
    act(() => qrows[0].click());
    expect(host.querySelector('.ca-botask-title')?.textContent).toBe('Log triage & infra decisions');
    // Recommended badge renders quietly beside the recommended option.
    expect(host.querySelector('.ca-question-rec')?.textContent).toBe('Recommended');
    const choices = host.querySelectorAll<HTMLButtonElement>('.ca-question-choice');
    act(() => choices[0].click());
    // Step 1 picked -> auto-advanced to blank Step 2 ("Push the cache check PR?").
    expect(host.querySelector('.ca-approval-label')?.textContent).toContain('Push the cache check PR?');
    const disabledAnswer = [...host.querySelectorAll<HTMLButtonElement>('.ca-composer-foot button')].find((b) => b.textContent?.includes('Answer'))!;
    expect(disabledAnswer.disabled).toBe(true);
    act(() => disabledAnswer.click());
    await settle();
    expect(engine.sent('bot_op')).toEqual([]);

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

  it('yields global ⌘⏎ to a pending tool approval so answering a selected ask (even after switching) leaves the tool approval pending', async () => {
    const waitingSession: Session = fx.session({
      key: 'claude:claude:sec',
      status: 'needs',
      asks: false,
      excerpt: 'Wants to run · terraform plan',
      bot: { id: 'b-sec', slug: 'security', name: 'Security', n: 14, current: true, paused: false },
    });
    engine.answer('session_pending', { id: 'tool-1', label: 'Bash', input: 'terraform plan', always: false });
    const host = document.body.appendChild(document.createElement('div'));
    root = createRoot(host);
    act(() =>
      root!.render(
        createElement(Reply, {
          session: waitingSession,
          terminal: 'Ghostty',
          onOpen: () => {},
          keys: true,
          docked: createElement(BotAskOver, { bot: botWith([ask1, ask2]), session: waitingSession, now: 5000, keys: true }),
        }),
      ),
    );
    await settle();
    // BotAskOver renders as a direct sibling alongside Approval and Composer, never nested inside
    // another `.ca-composer` (which would strip its rounded card chrome and flex sizing).
    const tray = host.querySelector('.ca-botask-tray')!;
    expect(tray.parentElement?.closest('.ca-composer')).toBeNull();
    // SessionApproval owns global ⌘⏎ (Allow), so BotAskOver does not advertise ⌘⏎ while tool approval is up.
    expect(tray.querySelector('.ca-composer-foot kbd')).toBeNull();
    // Switch from ask1 to ask2, fill both questions, and answer via ⌘⏎ inside the tray's own-answer box.
    act(() => tray.querySelector<HTMLButtonElement>('.ca-botask-qrow')!.click());
    act(() => host.querySelectorAll<HTMLButtonElement>('.ca-botask-tray .ca-question-choice')[0].click());
    const ownInput = host.querySelector<HTMLInputElement>('.ca-botask-tray .ca-question-own')!;
    act(() => {
      const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!;
      set.call(ownInput, 'Hold till Friday');
      ownInput.dispatchEvent(new Event('input', { bubbles: true }));
    });
    act(() => ownInput.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', metaKey: true, bubbles: true, cancelable: true })));
    await settle();
    expect(engine.sent('bot_op').map((m) => (m as { op: { op: string; ask_id?: string } }).op)).toEqual([
      {
        op: 'answer',
        id: 'b-sec',
        ask_id: 'ask-2',
        at: 2000,
        answers: {
          'Apply worker cap at 8?': ['Apply the cap now'],
          'Push the cache check PR?': ['Hold till Friday'],
        },
      },
    ]);
    // Tool approval was never allowed or touched.
    expect(engine.sent('session_answer')).toEqual([]);
  });

  it('mounts the ask tray inside BotPanel when the bot has no current session so archived-session asks remain answerable', async () => {
    const lane = fx.lane({ id: '/r/app', path: '/r/app', project: 'Northwind', callsign: 'api' });
    const bot = {
      id: 'b-sec',
      slug: 'security',
      name: 'Security',
      n: 14,
      said: 1000,
      paused: false,
      starting: false,
      past: [],
      runs: [],
      triggers: [],
      dashboards: [],
      attached: [],
      asks: [ask1],
      bot: { id: 'b-sec', slug: 'security', name: 'Security', account: '', folder: '/r/app', prompt: 'Watch.', may: { send: true, start: true, wake: false } },
    } as unknown as BotItem;
    engine.answer('bot_conversation', { start: 0, entries: [{ kind: 'ask', id: 'ask-1', at: 1000, title: 'Low disk cleanup', questions: ask1.questions }] });
    const standIn = fx.session({ key: 'bot:b-sec', title: 'Security', bot: { id: 'b-sec', slug: 'security', name: 'Security', n: 14, current: false, paused: false } });
    const host = document.body.appendChild(document.createElement('div'));
    root = createRoot(host);
    act(() =>
      root!.render(
        createElement(BotPanel, {
          bot,
          session: standIn,
          lane,
          now: 5000,
          usage: [],
          lanes: [lane],
          onEdit: () => {},
          report: { error: () => {}, info: () => {} },
        }),
      ),
    );
    await settle();
    expect(host.querySelector('.ca-botask-tray .ca-botask-title')?.textContent).toBe('Low disk cleanup');
    act(() => host.querySelectorAll<HTMLButtonElement>('.ca-botask-tray .ca-question-choice')[0].click());
    const answerBtn = [...host.querySelectorAll<HTMLButtonElement>('.ca-botask-tray .ca-composer-foot button')].find((b) => b.textContent?.includes('Answer'))!;
    act(() => answerBtn.click());
    await settle();
    expect(engine.sent('bot_op')).toEqual([
      {
        op: {
          op: 'answer',
          id: 'b-sec',
          ask_id: 'ask-1',
          at: 1000,
          answers: { 'Pick caches to clear:': ['Nx cache'] },
        },
        face: null,
      },
    ]);
  });

  it('advances the queue only after the bot’s final open ask closes, following triage vs workspace rules', async () => {
    const done: string[] = [];
    const triage = { onDone: (s: string) => done.push(s), hasNext: true, promptsAdvance: true };
    const host = show(botWith([ask1, ask2]), now, { keys: true, advance: triage });

    // Answering the first of two asks surfaces the second ask without advancing the outer queue.
    act(() => host.querySelectorAll<HTMLButtonElement>('.ca-question-choice')[0].click());
    const answerBtn = () => [...host.querySelectorAll<HTMLButtonElement>('.ca-composer-foot button')].find((b) => b.textContent?.includes('Answer'))!;
    act(() => answerBtn().click());
    await settle();
    expect(done).toEqual([]);
    expect(host.querySelector('.ca-botask-title')?.textContent).toBe('Log triage & infra decisions');

    // Dismissing the final open ask in a triage queue advances automatically.
    const dismissBtn = [...host.querySelectorAll<HTMLButtonElement>('.ca-composer-foot button')].find((b) => b.textContent?.trim() === 'Dismiss')!;
    act(() => dismissBtn.click());
    await settle();
    expect(done).toEqual(['dismissed.']);
  });

  it('stays on plain click in Sessions and advances on ⌘-click or ⌘⏎ for the final bot ask, but yields to a pending tool approval', async () => {
    const done: string[] = [];
    const workspace = { onDone: (s: string) => done.push(s), hasNext: true, promptsAdvance: false };

    // Plain click in Sessions answers without advancing.
    let host = show(botWith([ask1]), now, { advance: workspace });
    act(() => host.querySelectorAll<HTMLButtonElement>('.ca-question-choice')[0].click());
    const findAnswer = (el: HTMLElement) => [...el.querySelectorAll<HTMLButtonElement>('.ca-composer-foot button')].find((b) => b.textContent?.includes('Answer'))!;
    expect(findAnswer(host).title).toContain('⌘-click also goes on to the next');
    act(() => findAnswer(host).click());
    await settle();
    expect(done).toEqual([]);

    // ⌘-click in Sessions advances on the final ask.
    act(() => root?.unmount());
    host.remove();
    host = show(botWith([ask1]), now, { advance: workspace });
    act(() => host.querySelectorAll<HTMLButtonElement>('.ca-question-choice')[0].click());
    act(() => void findAnswer(host).dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, metaKey: true })));
    await settle();
    expect(done).toEqual(['answered.']);

    // ⌘⏎ in a triage queue advances on the final ask too.
    act(() => root?.unmount());
    host.remove();
    host = show(botWith([ask1]), now, { keys: true, advance: { onDone: (s) => done.push(s), hasNext: false, promptsAdvance: true } });
    act(() => host.querySelectorAll<HTMLButtonElement>('.ca-question-choice')[0].click());
    act(() => void window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', metaKey: true, bubbles: true, cancelable: true })));
    await settle();
    expect(done).toEqual(['answered.', 'answered.']);

    // If the session is also waiting on a blocking harness approval (!takesReply), closing the last bot ask must not advance past the approval.
    act(() => root?.unmount());
    host.remove();
    const blocked: Session = { ...now, status: 'needs', asks: false, need: 'approval' };
    host = show(botWith([ask1]), blocked, { keys: true, advance: { onDone: (s) => done.push(s), hasNext: true, promptsAdvance: true } });
    act(() => host.querySelectorAll<HTMLButtonElement>('.ca-question-choice')[0].click());
    act(() => findAnswer(host).click());
    await settle();
    expect(done).toEqual(['answered.', 'answered.']);
  });
});
