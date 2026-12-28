// @vitest-environment jsdom
import { afterEach, describe, expect, it } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import { createElement } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { botAskDraftKey, selectBotAsk } from '../botConversation';
import { writeDraft } from '../drafts';
import * as fx from '../testing/fixtures';
import type { AskArchive, AskArchiveSession, BotAsk, BotItem, Session } from '../types';
import { BotAskOver } from './BotAsk';
import { usePrLinks } from './PrLink';

// A bot's ask whose choice archives idle sessions (BotArchiveChoice.tsx in BotAsk.tsx's tray):
// shows each offered session with a clickable link and (when multiple) checkboxes, checks live
// board status, archives only on its own button click (`calls.rs` `bot_archive`), and leaves
// non-archiving choices to Answer as usual.

let root: Root | null = null;
afterEach(() => {
  act(() => root?.unmount());
  root = null;
  selectBotAsk('b-watch', null);
  writeDraft(botAskDraftKey('b-watch', 'ask-a'), '');
});

const AT = 1000;

function asking(sessions: AskArchiveSession[]): BotAsk {
  const archive: AskArchive = { option: 'Archive ready sessions', sessions };
  return {
    id: 'ask-a',
    at: 2000,
    title: 'Idle sessions to clean up',
    questions: [
      {
        question: 'Archive the finished idle sessions?',
        header: null,
        multiSelect: false,
        options: [
          { label: 'Archive ready sessions', description: 'Codealong archives them.' },
          { label: 'Keep open' },
        ],
      },
    ],
    archive,
  };
}

const botSession = fx.session({ key: 'claude:claude:watch', bot: { id: 'b-watch', slug: 'watch', name: 'Watch', n: 2, current: true, paused: false } });
const botWith = (ask: BotAsk) => ({ id: 'b-watch', name: 'Watch', asks: [ask] }) as unknown as BotItem;

const actions = { showSession: () => {}, openSession: () => {}, sessionMenu: () => {}, prMenu: () => {} };

function show(ask: BotAsk, sessions: Session[] = [], botOverride?: BotItem, withSession: Session | null = botSession): HTMLElement {
  const board = fx.board({ lanes: sessions.length ? [fx.lane({ id: '/r/app', sessions })] : [] });
  function Host() {
    usePrLinks([], board.lanes, actions, board);
    return createElement(BotAskOver, { bot: botOverride ?? botWith(ask), session: withSession, now: 5000 });
  }
  const host = document.body.appendChild(document.createElement('div'));
  root = createRoot(host);
  act(() => root!.render(createElement(Host)));
  return host;
}

const button = (host: HTMLElement) => host.querySelector<HTMLButtonElement>('.ca-askarchive-go');
const footButton = (host: HTMLElement, words: string) => [...host.querySelectorAll<HTMLButtonElement>('.ca-composer-foot button')].find((b) => b.textContent?.includes(words))!;

describe('a bot’s ask that archives idle sessions', () => {
  it('renders checkboxes, clickable session links, and archives only the checked sessions on click', async () => {
    const s1 = fx.session({ key: 'claude:claude:s1', title: 'Mac disk cleanup', status: 'idle', lastActivity: AT });
    const s2 = fx.session({ key: 'codex:codex:s2', title: 'Smoke test', status: 'idle', lastActivity: AT });

    let land: (v: unknown) => void = () => {};
    engine.answer('bot_archive', () => new Promise((resolve) => (land = resolve)));

    const host = show(
      asking([
        { key: s1.key, title: s1.title, reason: 'Build folder moved to T7', at: AT },
        { key: s2.key, title: s2.title, reason: 'Report sent, nothing left', at: AT },
      ]),
      [s1, s2],
    );
    await settle();

    // Archive choice is separated from the regular radio choices.
    expect([...host.querySelectorAll('.ca-question-choice')].map((c) => c.textContent)).toEqual(['Keep open']);
    expect(host.querySelectorAll('.ca-askarchive-row')).toHaveLength(2);
    expect(host.querySelectorAll('.ca-askarchive-row a.ca-sesslink')).toHaveLength(2);
    expect(button(host)?.textContent).toBe('Archive 2 sessions');

    // Uncheck the second session: button updates and only the first key is sent.
    const checks = [...host.querySelectorAll<HTMLInputElement>('.ca-askarchive-row input[type="checkbox"]')];
    expect(checks.map((c) => c.checked)).toEqual([true, true]);
    act(() => checks[1].click());
    await settle();
    expect(button(host)?.textContent).toBe('Archive 1 of 2 sessions');

    act(() => button(host)!.click());
    await settle();
    expect(button(host)?.textContent).toBe('Archiving…');
    expect(button(host)?.disabled).toBe(true);
    expect(engine.sent('bot_archive')).toEqual([{ bot: 'b-watch', ask: 'ask-a', keys: [s1.key] }]);

    act(() => land({ message: 'Archived “Mac disk cleanup”.', archived: [s1.key], already: [], kept: [] }));
    await settle();
    expect(host.querySelector('.ca-askarchive-note')?.textContent).toBe('Archived “Mac disk cleanup”.');
    expect(button(host)).toBeNull();
    expect(footButton(host, 'Dismiss').disabled).toBe(true);
  });

  it('marks sessions that became active or archived as stale and hides the button when none remain', async () => {
    const s1 = fx.session({ key: 'claude:claude:s1', title: 'Moved on', status: 'idle', lastActivity: AT + 500 });

    const host = show(asking([{ key: s1.key, title: s1.title, reason: 'Looks done', at: AT }]), [s1]);
    await settle();

    expect(host.querySelector('.ca-askarchive.is-stale')).not.toBeNull();
    expect(host.querySelector('.ca-askarchive-state')?.textContent).toBe('Active since it asked');
    expect(host.querySelector('.ca-askarchive-note')?.textContent).toBe('Active since it asked: nothing left to archive.');
    expect(button(host)).toBeNull();
  });

  it('surfaces refusal errors and lets the user keep open via Answer', async () => {
    const s1 = fx.session({ key: 'claude:claude:s1', title: 'Cleanup', status: 'idle', lastActivity: AT });
    engine.answer('bot_archive', () => {
      throw new Error('Nothing was archived: “Cleanup” stayed open (working now).');
    });

    const host = show(asking([{ key: s1.key, title: s1.title, reason: 'Looks done', at: AT }]), [s1]);
    await settle();
    act(() => button(host)!.click());
    await settle();
    expect(host.querySelector('.ca-askarchive-note.is-error')?.textContent).toBe('Nothing was archived: “Cleanup” stayed open (working now).');
    expect(button(host)?.disabled).toBe(false);

    // Clicking the non-archive choice and Answer still answers normally.
    act(() => host.querySelector<HTMLButtonElement>('.ca-question-choice')!.click());
    act(() => footButton(host, 'Answer').click());
    await settle();
    expect(engine.sent('bot_op')).toEqual([
      { op: { op: 'answer', id: 'b-watch', ask_id: 'ask-a', at: 2000, answers: { 'Archive the finished idle sessions?': ['Keep open'] } }, face: null },
    ]);
  });

  it('leaves a linked machine’s bot’s archive card to that machine', async () => {
    const ask = asking([{ key: 'claude:claude:s1', title: 'Cleanup', reason: 'Done', at: AT }]);
    const host = show(ask, [], { id: '@9f8e7d6c5b:b-watch', name: 'Watch', asks: [ask] } as unknown as BotItem, null);
    await settle();
    expect(host.querySelector('.ca-askarchive-note')?.textContent).toBe('Its machine archives them: pick it in Codealong there.');
    expect(button(host)).toBeNull();
  });
});
