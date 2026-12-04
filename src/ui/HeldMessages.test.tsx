// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { act, engine, settle } from '../testing/dom';
import * as fx from '../testing/fixtures';
import type { HeldMessage, Pending, Question, Session } from '../types';
import { Reply } from './SessionReply';

const question: Question = {
  question: 'Should we run the Northwind rollout in canary first, or ship all regions together?',
  header: 'Rollout plan',
  options: [
    { label: 'Canary first (Recommended)', description: 'Deploy to staging and 10% of traffic before full rollout.' },
    { label: 'All regions now', description: 'Skip the canary window and deploy everywhere at once.' },
  ],
};

const heldMsg = (over: Partial<HeldMessage> = {}): HeldMessage => ({
  id: 'h-1',
  from: 'Release helper',
  fromKey: 'claude:claude:rev',
  text: 'Use the canary rollout first and hold full cutover until error rates stay flat.',
  at: Date.now() - 120_000,
  ...over,
});

const waitingSession = (over: Partial<Session> = {}): Session =>
  fx.session({
    key: 'claude:claude:northwind',
    harness: 'claude',
    account: 'claude',
    status: 'needs',
    need: 'question',
    live: true,
    surface: 'cli',
    asks: false,
    hosted: false,
    heldStamp: '1:aaaa',
    ...over,
  });

function mount(session: Session) {
  engine.answer('device_start_options', () => ({ accounts: [], codexProjects: [], claudeModels: [] }));
  engine.answer('session_way', () => ({ kind: 'typed', app: 'Rex' }));
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  const onOpen = vi.fn();
  const render = (s: Session) => act(() => root.render(createElement(Reply, { session: s, terminal: 'Rex', onOpen })));
  render(session);
  return {
    host,
    rerender: render,
    unmount: () => {
      act(() => root.unmount());
      host.remove();
    },
  };
}

const click = (el: Element | null | undefined) => act(() => (el as HTMLElement).click());

describe('held outbox messages on pending cards', () => {
  it('shows held messages on a question card and uses one as the answer', async () => {
    const pending: Pending = {
      id: 'ask-42',
      label: 'Asks you · Rollout plan',
      input: null,
      cannot: null,
      instance: 9001,
      questions: [question],
      held: [heldMsg()],
    };
    engine.answer('session_pending', () => pending);
    engine.answer('session_use_held', () => 'Answered with the held message.');

    const { host, unmount } = mount(waitingSession());
    await settle();
    await settle();

    const strip = host.querySelector('.ca-held');
    expect(strip).not.toBeNull();
    expect(strip?.textContent).toContain('Held from Release helper');
    expect(strip?.textContent).toContain('Use the canary rollout first');

    const useBtn = [...(strip?.querySelectorAll('button') ?? [])].find((b) => b.textContent?.includes('Use as answer'));
    expect(useBtn).toBeDefined();
    click(useBtn);
    await settle();

    const call = engine.calls.filter((c) => c.cmd === 'session_use_held').at(-1);
    expect(call?.args).toEqual({ key: 'claude:claude:northwind', pendingId: 'ask-42', heldId: 'h-1', pendingInstance: 9001 });
    expect(host.querySelector('.ca-composer.is-questions')).toBeNull();
    unmount();
  });

  it('discards a held message without dismissing the open question and restores on error', async () => {
    const pending: Pending = {
      id: 'ask-43',
      label: 'Asks you · Rollout plan',
      input: null,
      cannot: null,
      questions: [question],
      held: [heldMsg({ id: 'h-1', from: 'First helper', text: 'First note' }), heldMsg({ id: 'h-2', from: 'Second helper', text: 'Second note' })],
    };
    engine.answer('session_pending', () => pending);
    engine.answer('session_discard_held', () => 'Discarded the held message.');

    const { host, unmount } = mount(waitingSession({ heldStamp: '2:aaaa' }));
    await settle();
    await settle();

    expect(host.querySelectorAll('.ca-held-item')).toHaveLength(2);
    click(host.querySelector('.ca-held-discard'));
    await settle();

    const call = engine.calls.filter((c) => c.cmd === 'session_discard_held').at(-1);
    expect(call?.args).toEqual({ key: 'claude:claude:northwind', id: 'h-1' });
    expect(host.querySelectorAll('.ca-held-item')).toHaveLength(1);
    expect(host.querySelector('.ca-held')?.textContent).toContain('Second note');
    expect(host.querySelector('.ca-composer.is-questions')).not.toBeNull();

    // If discarding an in-flight message fails, the item comes back and the error is shown.
    engine.answer('session_discard_held', () => Promise.reject(new Error('That message is being sent right now and couldn’t be discarded.')));
    click(host.querySelector('.ca-held-discard'));
    await settle();
    expect(host.querySelectorAll('.ca-held-item')).toHaveLength(1);
    expect(host.querySelector('.ca-composer-note.is-error')?.textContent).toContain('being sent right now');
    unmount();
  });

  it('omits Use as answer on tool approvals, harness dialogs, and choices-only forms, keeping Discard', async () => {
    const approval: Pending = {
      id: 'ask-99',
      label: 'Bash · `npm test`',
      input: 'npm test',
      cannot: null,
      held: [heldMsg({ from: 'Side conversation', fromKey: undefined, fromSide: 's-1' })],
    };
    engine.answer('session_pending', () => approval);

    const { host, unmount } = mount(waitingSession({ need: 'approval' }));
    await settle();
    await settle();

    const strip = host.querySelector('.ca-held');
    expect(strip?.textContent).toContain('Held from Side conversation');
    expect([...(strip?.querySelectorAll('button') ?? [])].some((b) => b.textContent?.includes('Use as answer'))).toBe(false);
    expect(strip?.querySelector('.ca-held-discard')).not.toBeNull();
    unmount();

    // Harness dialog (`dialog: true`) also omits Use as answer.
    const dialogPending: Pending = {
      id: 'dialog-1',
      label: 'Auto mode',
      input: null,
      cannot: null,
      dialog: true,
      questions: [{ question: 'Make auto mode the default?', options: [{ label: 'Yes' }, { label: 'No' }] }],
      held: [heldMsg()],
    };
    engine.answer('session_pending', () => dialogPending);
    const second = mount(waitingSession({ key: 'claude:claude:dialog-test' }));
    await settle();
    await settle();
    const secondStrip = second.host.querySelector('.ca-held');
    expect(secondStrip).not.toBeNull();
    expect([...(secondStrip?.querySelectorAll('button') ?? [])].some((b) => b.textContent?.includes('Use as answer'))).toBe(false);
    second.unmount();

    // Choices-only ACP form (`form.choicesOnly: true`, e.g. fallback-model consent) also omits Use as answer.
    const consentPending: Pending = {
      id: 'form-9',
      label: 'Retry on fallback model?',
      input: null,
      cannot: null,
      questions: [{ question: 'Retry on Sonnet?', options: [{ label: 'Yes' }, { label: 'No' }], form: { choicesOnly: true, required: true, secret: false } }],
      held: [heldMsg()],
    };
    engine.answer('session_pending', () => consentPending);
    const third = mount(waitingSession({ key: 'claude:claude:consent-test', hosted: true }));
    await settle();
    await settle();
    const thirdStrip = third.host.querySelector('.ca-held');
    expect(thirdStrip).not.toBeNull();
    expect([...(thirdStrip?.querySelectorAll('button') ?? [])].some((b) => b.textContent?.includes('Use as answer'))).toBe(false);
    expect(thirdStrip?.querySelector('.ca-held-discard')).not.toBeNull();
    third.unmount();

    // Plain MCP string field (`choicesOnly: false`, `secret: false`, no hint) flagged by the
    // engine via `noMessageAnswer: true` also omits Use as answer while keeping Discard.
    const mcpPlainPending: Pending = {
      id: 'form-mcp-1',
      label: 'Enter environment name',
      input: null,
      cannot: null,
      noMessageAnswer: true,
      questions: [{ question: 'Environment', options: [], form: { choicesOnly: false, required: true, secret: false } }],
      held: [heldMsg()],
    };
    engine.answer('session_pending', () => mcpPlainPending);
    const fourth = mount(waitingSession({ key: 'claude:claude:mcp-plain-test', hosted: true }));
    await settle();
    await settle();
    const fourthStrip = fourth.host.querySelector('.ca-held');
    expect(fourthStrip).not.toBeNull();
    expect([...(fourthStrip?.querySelectorAll('button') ?? [])].some((b) => b.textContent?.includes('Use as answer'))).toBe(false);
    expect(fourthStrip?.querySelector('.ca-held-discard')).not.toBeNull();
    fourth.unmount();
  });

  it('refreshes session_pending when session.heldStamp changes, including same-count replacements', async () => {
    let calls = 0;
    const base: Pending = { id: 'ask-55', label: 'Asks you', input: null, cannot: null, questions: [question], held: [] };
    engine.answer('session_pending', () => {
      calls += 1;
      if (calls === 1) return base;
      if (calls === 2) return { ...base, held: [heldMsg({ id: 'h-a', from: 'First helper', text: 'First held text' })] };
      return { ...base, held: [heldMsg({ id: 'h-b', from: 'Second helper', text: 'Replacement held text' })] };
    });

    const s = waitingSession({ key: 'claude:claude:refresh', heldStamp: undefined });
    const { host, rerender, unmount } = mount(s);
    await settle();
    await settle();
    expect(host.querySelector('.ca-held')).toBeNull();

    rerender({ ...s, heldStamp: '1:aaaa' });
    await settle();
    await settle();
    expect(host.querySelector('.ca-held')?.textContent).toContain('First held text');

    // Same count (1), different stamp when one held message is replaced by another.
    rerender({ ...s, heldStamp: '1:bbbb' });
    await settle();
    await settle();
    expect(host.querySelector('.ca-held')?.textContent).toContain('Replacement held text');
    unmount();
  });
});
