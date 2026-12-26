// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { act, engine, mountHook, settle } from '../testing/dom';
import { createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { botAskDraftKey, botAskUiOf, botViewOf, selectBotAsk, showBotConversation, showBotSession } from '../botConversation';
import { dismiss, sendAhead } from '../ahead';
import { readDraft, writeDraft, writtenAnswers } from '../drafts';
import * as fx from '../testing/fixtures';
import type { BotEntry, BotItem, QueuedMessage } from '../types';
import type { FindAsk } from './ThreadFind';
import { BotConversation, useBotPanel } from './BotConversation';

// The conversation watches its view's height with ResizeObserver, which jsdom omits.
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

// A bot's session's panel (BotConversation.tsx `useBotPanel`): what a search found its session by
// opens its record on those words, from its conversation or with the record open on others.

const s = fx.session({ key: 'claude:claude:sec', bot: { id: 'b-sec', slug: 'security', name: 'Security', n: 3, current: true, paused: false } });
const bot = { id: 'b-sec', name: 'Security', n: 3, past: [] } as unknown as BotItem;

describe('a bot’s session’s panel', () => {
  it('opens its record on what a search found it by, from its conversation and from the record', () => {
    const panel = mountHook((find: FindAsk | null) => useBotPanel(s, bot, 0, find), null as FindAsk | null);
    expect(panel.current.record).toBe(false);
    panel.rerender({ words: 'rate limit', n: 1 });
    expect(botViewOf(s.key)).toEqual({ session: true, find: { words: 'rate limit', n: 1 } });
    expect(panel.current.record).toBe(true);
    expect(panel.current.find).toEqual({ words: 'rate limit', n: 1 });
    // Open on a turn's words, then another hit: the hit's words.
    showBotSession(s.key, 'One: the signing key');
    panel.rerender({ words: 'lockfile', n: 2 });
    expect(panel.current.find).toEqual({ words: 'lockfile', n: 2 });
    // Back to the conversation, the same hit doesn't open it again.
    showBotConversation(s.key);
    panel.rerender({ words: 'lockfile', n: 2 });
    expect(panel.current.record).toBe(false);
    panel.unmount();
  });

  it('goes between its conversation and its record from the header’s button', () => {
    const panel = mountHook(() => useBotPanel(s, bot, 0, null));
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    const button = () => {
      act(() => root.render(createElement('div', null, panel.current.button)));
      return host.querySelector<HTMLButtonElement>('.ca-botconv-view')!;
    };
    expect(button().getAttribute('aria-pressed')).toBe('false');
    act(() => button().click());
    panel.rerender();
    expect(panel.current.record).toBe(true);
    expect(botViewOf(s.key)).toEqual({ session: true, find: null });
    expect(button().getAttribute('aria-pressed')).toBe('true');
    act(() => button().click());
    panel.rerender();
    expect(panel.current.record).toBe(false);
    act(() => root.unmount());
    panel.unmount();
  });

  it('shows neither, nor the header’s button, while the panel shows its terminal', () => {
    const panel = mountHook(() => useBotPanel(s, bot, 0, null, true));
    expect(panel.current).toEqual({ shown: null, record: false, find: null });
    panel.unmount();
  });

  it('marks its replies in its session’s record, once that shows', async () => {
    engine.answer('bot_conversation', {
      start: 0,
      entries: [
        { kind: 'reply', at: 1_000, from: 900, to: 1_000, session: s.key, n: 3, text: 'The deploy failed at the image gate.' },
        { kind: 'reply', at: 500, from: 400, to: 500, session: 'claude:claude:sec-before-move', n: 3, text: 'Said before it moved.' },
        { kind: 'reply', at: 2_000, from: 1_900, session: 'claude:claude:sec-2', n: 2, text: 'An earlier session’s.' },
      ],
    });
    showBotConversation(s.key);
    const panel = mountHook(() => useBotPanel(s, bot, 0, null));
    await settle();
    expect(panel.current.toYou).toBeUndefined();
    act(() => showBotSession(s.key, null));
    panel.rerender();
    await settle();
    expect([...(panel.current.toYou?.keys() ?? [])]).toEqual(['The deploy failed at the image gate.', 'Said before it moved.']);
    showBotConversation(s.key);
    panel.unmount();
  });

  it('is any other session’s record, with what a search found it by', () => {
    const other = fx.session({ key: 'claude:claude:plain' });
    const panel = mountHook(() => useBotPanel(other, undefined, 0, { words: 'x', n: 1 }));
    expect(panel.current).toEqual({ shown: null, record: true, find: { words: 'x', n: 1 } });
    expect(botViewOf(other.key).session).toBe(false);
    panel.unmount();
  });

  it('writes a quiet turn’s words with their marks, and shows it in the session from its own button', async () => {
    engine.answer('bot_conversation', {
      start: 0,
      entries: [
        { kind: 'turn', at: 1_000, from: 900, session: s.key, n: 3, cause: '“nightly scan” finished', text: '**Where it stands:** `api#12` is waiting on review.' },
        { kind: 'turn', at: 2_000, from: 1_900, session: s.key, n: 3, cause: '“nightly scan” finished', text: 'Nothing new.' },
      ],
    });
    const shown: (string | null)[] = [];
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => root.render(createElement(BotConversation, { bot: { ...bot, said: 2_000 } as BotItem, session: { ...s, status: 'idle' as const }, now: 3_000, onShowSession: (w) => shown.push(w) })));
    await settle();
    act(() => host.querySelector<HTMLButtonElement>('.ca-botconv-quiet-head')!.click());
    const first = host.querySelector('.ca-botconv-quiet-list li')!;
    expect(first.querySelector('strong')?.textContent).toBe('Where it stands:');
    expect(first.querySelector('code')?.textContent).toBe('api#12');
    expect(first.textContent).not.toContain('**');
    expect(host.querySelectorAll('.ca-botconv-quiet-list .ca-botconv-show')).toHaveLength(2);
    act(() => first.querySelector<HTMLButtonElement>('.ca-botconv-show')!.click());
    expect(shown).toHaveLength(1);
    act(() => root.unmount());
  });

  it('shows a turn of an earlier session, put away in the archive once another took over, at its words', async () => {
    engine.answer('bot_conversation', {
      start: 0,
      entries: [
        { kind: 'reply', at: 1_000, from: 900, session: 'claude:claude:sec-13', n: 13, text: 'One: the **signing key** is due 12-27.' },
        { kind: 'took-over', at: 2_000, session: s.key, n: 14, text: 'Session 14 took over' },
      ],
    });
    const now14 = { ...s, status: 'idle' as const, bot: { ...s.bot!, n: 14 } };
    const bot14 = { ...bot, n: 14, worktree: '/r/northwind/api', said: 2_000 } as unknown as BotItem;
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => root.render(createElement(BotConversation, { bot: bot14, session: now14, now: 3_000, onShowSession: () => {} })));
    await settle();
    // Its words as a session's reply reads, with no name over them: when, under them.
    const reply = host.querySelector('.ca-botconv-said')!;
    expect(reply.textContent).not.toContain('Security');
    expect(reply.querySelector('.ca-botconv-foot')?.textContent).toMatch(/^just now/);
    const link = host.querySelector<HTMLButtonElement>('.ca-botconv-foot .ca-botconv-show[aria-label="Show it in the session"]');
    expect(link).toBeDefined();
    act(() => link!.click());
    await settle();
    expect(engine.sent('show_main')).toEqual([{ reveal: { kind: 'session', laneId: '/r/northwind/api', key: 'claude:claude:sec-13', find: 'One: the signing key is due 12-27.' } }]);
    act(() => root.unmount());
  });

  it('shows a live waiting line below the conversation while an idle bot waits on reporting helpers', async () => {
    engine.answer('bot_conversation', {
      start: 0,
      entries: [{ kind: 'reply', at: 1_000, from: 900, session: s.key, n: 3, text: 'Dispatched two helpers.' }],
    });
    const waiting = { ...s, status: 'idle' as const, waitingHelpers: { working: 2, waiting: 1, since: Date.now() - 120_000 } };
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => root.render(createElement(BotConversation, { bot: { ...bot, said: 1_000 } as BotItem, session: waiting, now: Date.now(), onShowSession: () => {} })));
    await settle();
    const line = host.querySelector('.ca-working.is-waiting');
    expect(line?.textContent).toContain('Waiting on 3 helpers · 1 needs you');
    act(() => root.unmount());
  });

  it('renders open asks as clickable pointers to the tray and answered/dismissed asks inline', async () => {
    selectBotAsk('b-sec', null);
    writeDraft(
      botAskDraftKey('b-sec', 'ask-multi'),
      writtenAnswers({ call: 'ask-multi', picks: { 'Apply cap?': ['Apply'] }, own: {}, at: 1 }),
    );
    engine.answer('bot_conversation', {
      start: 0,
      entries: [
        {
          kind: 'ask',
          id: 'ask-done',
          at: 1_000,
          session: s.key,
          n: 3,
          title: 'Dashboard refresh',
          questions: [
            { question: 'Relabel?', header: 'KSI cards', options: [{ label: 'Relabel Open' }], multiSelect: false },
            { question: 'What should happen with the stale draft after relabeling?', options: [{ label: 'Archive' }], multiSelect: false },
          ],
        },
        {
          kind: 'you',
          at: 1_100,
          text: 'Relabel Open',
          replyTo: 'ask-done',
          answers: {
            'Relabel?': ['Relabel Open'],
            'What should happen with the stale draft after relabeling?': ['Archive'],
          },
        },
        {
          kind: 'ask',
          id: 'ask-line',
          at: 1_500,
          session: s.key,
          n: 3,
          title: 'Low disk',
          questions: [{ question: 'Clear cache?', options: [{ label: 'Clear' }], multiSelect: true }],
        },
        {
          kind: 'ask',
          id: 'ask-multi',
          at: 2_000,
          session: s.key,
          n: 3,
          title: 'Log triage',
          questions: [
            { question: 'Apply cap?', header: 'Worker cap', options: [{ label: 'Apply' }], multiSelect: false },
            { question: 'Push PR?', header: 'Cache PR', options: [{ label: 'Push' }], multiSelect: false },
          ],
        },
        {
          kind: 'ask',
          id: 'ask-drop',
          at: 2_500,
          session: s.key,
          n: 3,
          title: 'Old alert',
          questions: [{ question: 'Post?', options: [{ label: 'Post' }], multiSelect: false }],
        },
        { kind: 'dismiss', at: 2_600, replyTo: 'ask-drop', text: 'Auto-resolved' },
      ],
    });
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => root.render(createElement(BotConversation, { bot: { ...bot, said: 2_600 } as BotItem, session: { ...s, status: 'idle' as const }, now: 3_000, onShowSession: () => {} })));
    await settle();
    // Answered ask renders as a quiet expandable ToolLine row on the left, while your answers render
    // in the same right-aligned `<YourAnswers>` bubble as agent sessions (chip for headers, muted
    // wrapping question text for headerless questions).
    const past = host.querySelector('.ca-botask-past:not(.is-dismissed)')!;
    expect(past.textContent).toContain('Asked you · Dashboard refresh');
    act(() => past.querySelector<HTMLButtonElement>('.ca-thread-toolhead')!.click());
    expect(past.querySelector('.ca-questions')?.textContent).toContain('Relabel Open');
    const bubble = host.querySelector('.ca-thread-said.is-you .ca-thread-you.ca-thread-answers')!;
    expect(bubble.querySelectorAll('.ca-thread-answered')).toHaveLength(2);
    expect(bubble.querySelector('.ca-chip.ca-thread-asked')?.textContent).toBe('KSI cards');
    expect(bubble.querySelector('.ca-thread-asked.is-question')?.textContent).toContain('What should happen with the stale draft');
    expect(bubble.textContent).toContain('Relabel Open');
    expect(bubble.textContent).toContain('Archive');
    expect(host.querySelector('.ca-botask-conv.is-line')?.textContent).toContain('Low disk');
    expect(host.querySelector('.ca-botask-conv:not(.is-line)')?.textContent).toContain('1 of 2 answered');
    expect(host.querySelector('.ca-botask-past.is-dismissed')?.textContent).toContain('Dismissed · Old alert');
    act(() => host.querySelector<HTMLButtonElement>('.ca-botask-conv:not(.is-line) .ca-botask-conv-open')!.click());
    expect(botAskUiOf('b-sec').selected).toBe('ask-multi');
    writeDraft(botAskDraftKey('b-sec', 'ask-multi'), '');
    selectBotAsk('b-sec', null);
    act(() => root.unmount());
  });

  it('draws an untitled ask’s question as one line in its rows and as Markdown in your answers', async () => {
    // Named by its question, which is Markdown as the bot wrote it: its rows showed the marks as
    // written, and so did your answers' bubble (2026-12-15).
    selectBotAsk('b-sec', null);
    const question = 'Include [#42](https://github.com/northwind/app/pull/42) in the deploy? It’s the **only pending change**.\n\nIt adds the `campaigns` table.';
    const line = 'Include #42 in the deploy? It’s the only pending change. It adds the campaigns table.';
    const plain = 'Include #42 in the deploy? It’s the only pending change.\n\nIt adds the campaigns table.';
    engine.answer('bot_conversation', {
      start: 0,
      entries: [
        { kind: 'ask', id: 'ask-deploy', at: 1_000, session: s.key, n: 3, questions: [{ question, options: [{ label: 'Include it' }], multiSelect: false }] },
        { kind: 'you', at: 1_100, text: 'Include it', replyTo: 'ask-deploy', answers: { [question]: ['Include it'] } },
        { kind: 'ask', id: 'ask-again', at: 1_500, session: s.key, n: 3, questions: [{ question, options: [{ label: 'Include it' }], multiSelect: false }] },
      ],
    });
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => root.render(createElement(BotConversation, { bot: { ...bot, said: 1_500 } as BotItem, session: { ...s, status: 'idle' as const }, now: 3_000, onShowSession: () => {} })));
    await settle();
    const past = host.querySelector('.ca-botask-past .ca-thread-toollabel')!;
    expect(past.textContent).toBe(`Asked you · ${line}`);
    expect(past.getAttribute('title')).toBe(`Asked you · ${plain}`);
    expect(past.querySelector('strong')?.textContent).toBe('only pending change');
    expect(past.querySelector('a')).toBeNull();
    const open = host.querySelector('.ca-botask-conv.is-line .ca-botask-conv-name')!;
    expect(open.textContent).toBe(line);
    expect(open.getAttribute('title')).toBe(plain);
    const asked = host.querySelector('.ca-thread-answers .ca-thread-asked.is-question')!;
    expect(asked.querySelectorAll(':scope > p')).toHaveLength(2);
    expect(asked.querySelector('a.ca-md-a')?.getAttribute('href')).toBe('https://github.com/northwind/app/pull/42');
    expect(asked.textContent).not.toContain('**');
    act(() => root.unmount());
  });

  it('shows queued user messages with Send now, Edit and Remove, hides non-user queued items, and omits Watch it in the session', async () => {
    engine.answer('bot_conversation', {
      start: 0,
      entries: [{ kind: 'reply', at: 1_000, from: 900, session: s.key, n: 3, text: 'Morning sweep complete.' }],
    });
    engine.answer('session_steer', 'Sent into the turn.');
    engine.answer('session_unqueue', { message: 'Removed.', requeued: [] });

    const userQ1: QueuedMessage = { id: 'acp-q-1', at: 2_000, text: 'Check PR #42 next' };
    const userQ2: QueuedMessage = { id: 'acp-q-2', at: 2_100, text: 'Also check lockfiles' };
    const codealongQ: QueuedMessage = {
      id: 'acp-q-3',
      at: 2_200,
      text: '[Codealong · PR news · not from your user; reply here]\n\nPR #42 approved.',
      own: { said: 'PR #42 approved.', glance: { about: 'pr', parts: [{ line: 'PR #42 approved.' }] } },
    };
    const peerQ: QueuedMessage = {
      id: 'acp-q-4',
      at: 2_300,
      text: '[Codealong · message from “Helper” · reply here]\n\nFinished scan.',
      said: 'Finished scan.',
      from: 'Helper',
    };
    const schedQ: QueuedMessage = {
      id: 'acp-q-5',
      at: 2_400,
      text: 'Run sweep.\n\nThis comes from the schedule “Weekday sweep”: 9:00.',
    };
    const busy = {
      ...s,
      status: 'working' as const,
      hosted: true,
      steerable: true,
      lastPromptAt: 1_900,
      queued: [userQ1, userQ2, codealongQ, peerQ, schedQ],
    };

    writeDraft(s.key, '');
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => root.render(createElement(BotConversation, { bot: { ...bot, said: 1_000 } as BotItem, session: busy, now: 3_000, onShowSession: () => {}, answeredBelow: true })));
    await settle();

    // AtWork shows "At work" without "Watch it in the session", while the reply's ShowTurn stays.
    expect(host.querySelector('.ca-botconv-atwork')?.textContent).toContain('At work');
    expect(host.textContent).not.toContain('Watch it in the session');
    expect(host.querySelector('.ca-botconv-said .ca-botconv-show')).not.toBeNull();

    // Only user queued messages show — Codealong, peer, and schedule queued items stay out.
    const queuedBubbles = host.querySelectorAll('.ca-thread-said.is-you.is-ahead');
    expect(queuedBubbles).toHaveLength(2);
    expect(queuedBubbles[0].textContent).toContain('Check PR #42 next');
    expect(queuedBubbles[0].textContent).toContain('Queued until this turn ends');
    expect(queuedBubbles[1].textContent).toContain('Also check lockfiles');
    expect(host.textContent).not.toContain('PR #42 approved');
    expect(host.textContent).not.toContain('Finished scan');
    expect(host.textContent).not.toContain('Weekday sweep');

    // Edit removes the queued message and puts its words into the session's reply draft.
    const editBtn = queuedBubbles[1].querySelector<HTMLButtonElement>('.ca-thread-editheld')!;
    expect(editBtn.getAttribute('aria-label')).toBe('Edit');
    act(() => editBtn.click());
    await settle();
    expect(engine.sent('session_unqueue')).toEqual([{ key: s.key, id: 'acp-q-2' }]);
    expect(readDraft(s.key)).toBe('Also check lockfiles');
    writeDraft(s.key, '');

    // Send now steers the queued message immediately.
    const sendNowBtn = queuedBubbles[0].querySelector<HTMLButtonElement>('.ca-thread-sendnow')!;
    expect(sendNowBtn.getAttribute('aria-label')).toBe('Send now');
    act(() => sendNowBtn.click());
    await settle();
    expect(engine.sent('session_steer')).toEqual([{ key: s.key, id: 'acp-q-1' }]);

    // Non-steerable hosted session still offers Edit and Remove without Send now.
    const nonSteerable = { ...busy, steerable: false, queued: [{ id: 'acp-q-6', at: 2_500, text: 'Wait for end' }] };
    act(() => root.render(createElement(BotConversation, { bot: { ...bot, said: 1_000 } as BotItem, session: nonSteerable, now: 3_000, onShowSession: () => {}, answeredBelow: true })));
    await settle();
    const bubble = host.querySelector('.ca-thread-said.is-you.is-ahead[data-prompt="queued:acp-q-6"]')!;
    expect(bubble.querySelector('.ca-thread-sendnow')).toBeNull();
    expect(bubble.querySelector('.ca-thread-editheld')).not.toBeNull();
    const removeBtn = bubble.querySelector<HTMLButtonElement>('.ca-thread-unqueue')!;
    expect(removeBtn.getAttribute('aria-label')).toBe('Remove');
    act(() => removeBtn.click());
    await settle();
    expect(engine.sent('session_unqueue')).toContainEqual({ key: s.key, id: 'acp-q-6' });

    act(() => root.unmount());
  });

  it('keeps a failed Send now alert visible when the message has left the queue', async () => {
    engine.answer('bot_conversation', {
      start: 0,
      entries: [{ kind: 'reply', at: 1_000, from: 900, session: s.key, n: 3, text: 'Ready.' }],
    });
    engine.answer('session_steer', () => Promise.reject(new Error("Couldn't confirm Send now (timed out): it may have already reached the agent, so it wasn't put back in the queue.")));

    const busy = {
      ...s,
      status: 'working' as const,
      hosted: true,
      steerable: true,
      lastPromptAt: 1_900,
      queued: [{ id: 'acp-q-uncertain', at: 2_000, text: 'Do not send twice' }],
    };
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => root.render(createElement(BotConversation, { bot: { ...bot, said: 1_000 } as BotItem, session: busy, now: 3_000, onShowSession: () => {}, answeredBelow: true })));
    await settle();

    act(() => host.querySelector<HTMLButtonElement>('.ca-thread-sendnow')!.click());
    await settle();

    // Board updates with the queue now empty (uncertain delivery wasn't requeued): standalone
    // alert must still remain visible until dismissed.
    act(() => root.render(createElement(BotConversation, { bot: { ...bot, said: 1_000 } as BotItem, session: { ...busy, queued: [] }, now: 3_100, onShowSession: () => {}, answeredBelow: true })));
    await settle();
    const alert = host.querySelector('[role="alert"]');
    expect(alert?.textContent).toContain("Couldn't confirm Send now (timed out)");
    act(() => alert!.querySelector<HTMLButtonElement>('button[aria-label="Stop showing this"]')!.click());
    expect(host.querySelector('[role="alert"]')).toBeNull();

    act(() => root.unmount());
  });

  it('renders an earlier optimistic Sent message above a later message that already landed in the conversation', async () => {
    const t0 = Date.now();
    const busy = { ...s, key: 'claude:claude:bot-order-test', status: 'working' as const, lastActivity: t0 - 5_000, lastPromptAt: t0 - 5_000 };
    const orderBot = { ...bot, id: 'b-order', said: t0 } as unknown as BotItem;
    let conv: { start: number; entries: BotEntry[] } = {
      start: 0,
      entries: [{ kind: 'reply', at: t0 - 10_000, from: t0 - 20_000, session: busy.key, n: 3, text: 'Everything is published.' }],
    };
    engine.answer('bot_conversation', () => conv);
    engine.answer('send_to_session', () => ({ message: 'Sent.', opened: false, fellBack: false, uncertain: false, toBot: false }));

    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => root.render(createElement(BotConversation, { bot: orderBot, session: busy, now: t0, onShowSession: () => {} })));
    await settle();

    // Send Message 1 first, then Message 2; suppose Message 2 lands in conversation.jsonl before Message 1.
    await act(async () => {
      await sendAhead(busy, 'First message about floorplans');
    });
    const t2 = Date.now() + 50;
    await act(async () => {
      await sendAhead(busy, 'Second message about fun spaces');
    });
    conv = {
      start: 0,
      entries: [...conv.entries, { kind: 'you', at: t2, session: busy.key, n: 3, text: 'Second message about fun spaces' }],
    };
    act(() => root.render(createElement(BotConversation, { bot: { ...orderBot, said: t2 } as unknown as BotItem, session: busy, now: t2 + 100, onShowSession: () => {} })));
    await settle();

    const bubbles = [...host.querySelectorAll('.ca-thread-said.is-you')].map((el) => el.textContent ?? '');
    expect(bubbles).toHaveLength(2);
    expect(bubbles[0]).toContain('First message about floorplans');
    expect(bubbles[0]).toContain('Sent');
    expect(bubbles[1]).toContain('Second message about fun spaces');
    expect(bubbles[1]).not.toContain('Sent');

    // Clean up optimistic send left in module-level `ahead` store.
    const aheadId = host.querySelector('.ca-thread-said.is-ahead')?.getAttribute('data-prompt')?.replace(/^ahead:/, '');
    if (aheadId) act(() => dismiss(aheadId));
    act(() => root.unmount());
  });
});
