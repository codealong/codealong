// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { act, engine, settle } from '../testing/dom';
import * as fx from '../testing/fixtures';
import type { HeldMessage, Pending, Question, Session } from '../types';
import { Reply } from './SessionReply';

const question: Question = {
  question: 'Do we commit to an upgrade, or give the rationale?',
  header: 'Phones, DLP',
  options: [
    { label: 'Rationale only (Recommended)', description: 'State the controls and say it is by design for now.' },
    { label: 'Commit to the upgrade', description: 'Check pricing and commit by a date.' },
  ],
};

const heldMsg = (over: Partial<HeldMessage> = {}): HeldMessage => ({
  id: 'h-1',
  from: 'Security review',
  fromKey: 'claude:claude:rev',
  text: 'Use the by-design rationale for items 11 and 12; keep the upgrade as a fallback.',
  at: Date.now() - 120_000,
  ...over,
});

const waitingSession = (over: Partial<Session> = {}): Session =>
  fx.session({
    key: 'claude:claude:mortenson',
    harness: 'claude',
    account: 'claude',
    status: 'needs',
    need: 'question',
    live: true,
    surface: 'cli',
    asks: false,
    hosted: false,
    heldMessages: 1,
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
      label: 'Asks you · Phones, DLP',
      input: null,
      cannot: null,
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
    expect(strip?.textContent).toContain('Held from Security review');
    expect(strip?.textContent).toContain('Use the by-design rationale');

    const useBtn = [...(strip?.querySelectorAll('button') ?? [])].find((b) => b.textContent?.includes('Use as answer'));
    expect(useBtn).toBeDefined();
    click(useBtn);
    await settle();

    const call = engine.calls.filter((c) => c.cmd === 'session_use_held').at(-1);
    expect(call?.args).toEqual({ key: 'claude:claude:mortenson', pendingId: 'ask-42', heldId: 'h-1' });
    expect(host.querySelector('.ca-composer.is-questions')).toBeNull();
    unmount();
  });

  it('discards a held message without dismissing the open question', async () => {
    const pending: Pending = {
      id: 'ask-43',
      label: 'Asks you · Phones, DLP',
      input: null,
      cannot: null,
      questions: [question],
      held: [heldMsg({ id: 'h-1', from: 'First helper', text: 'First note' }), heldMsg({ id: 'h-2', from: 'Second helper', text: 'Second note' })],
    };
    engine.answer('session_pending', () => pending);
    engine.answer('session_discard_held', () => 'Discarded the held message.');

    const { host, unmount } = mount(waitingSession({ heldMessages: 2 }));
    await settle();
    await settle();

    expect(host.querySelectorAll('.ca-held-item')).toHaveLength(2);
    click(host.querySelector('.ca-held-discard'));
    await settle();

    const call = engine.calls.filter((c) => c.cmd === 'session_discard_held').at(-1);
    expect(call?.args).toEqual({ key: 'claude:claude:mortenson', id: 'h-1' });
    expect(host.querySelectorAll('.ca-held-item')).toHaveLength(1);
    expect(host.querySelector('.ca-held')?.textContent).toContain('Second note');
    expect(host.querySelector('.ca-composer.is-questions')).not.toBeNull();
    unmount();
  });

  it('omits Use as answer on tool approvals and harness dialogs, keeping Discard', async () => {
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
  });

  it('refreshes session_pending when session.heldMessages changes', async () => {
    let calls = 0;
    const base: Pending = { id: 'ask-55', label: 'Asks you', input: null, cannot: null, questions: [question], held: [] };
    engine.answer('session_pending', () => {
      calls += 1;
      return calls === 1 ? base : { ...base, held: [heldMsg()] };
    });

    const s = waitingSession({ key: 'claude:claude:refresh', heldMessages: 0 });
    const { host, rerender, unmount } = mount(s);
    await settle();
    await settle();
    expect(host.querySelector('.ca-held')).toBeNull();

    rerender({ ...s, heldMessages: 1 });
    await settle();
    await settle();
    expect(host.querySelector('.ca-held')?.textContent).toContain('Held from Security review');
    unmount();
  });
});
