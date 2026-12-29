// @vitest-environment jsdom
import { afterEach, describe, expect, it } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import { createElement } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { botAskDraftKey, foldBotAsk, selectBotAsk } from '../botConversation';
import { readDraft, writeDraft } from '../drafts';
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
  foldBotAsk('b-watch', false);
  selectBotAsk('b-watch', null);
  writeDraft(botAskDraftKey('b-watch', 'ask-a'), '');
  writeDraft(botAskDraftKey('b-watch', 'ask-b'), '');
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
        { key: s2.key, title: s2.title, reason: 'Report sent, nothing left', at: AT, worktree: true },
      ]),
      [s1, s2],
    );
    await settle();

    // Archive choice is separated from the regular radio choices.
    expect([...host.querySelectorAll('.ca-question-choice')].map((c) => c.textContent)).toEqual(['Keep open']);
    expect(host.querySelectorAll('.ca-askarchive-row')).toHaveLength(2);
    expect(host.querySelectorAll('.ca-askarchive-row a.ca-sesslink')).toHaveLength(2);
    expect(button(host)?.textContent).toBe('Archive 2 sessions');
    const terms = () => host.querySelector('.ca-askarchive-terms')?.textContent;
    expect(terms()).toContain('The worktree of “Smoke test” is removed only if nothing in it would be lost.');

    // Uncheck the second session by clicking its visible checkbox face (label forwarding) and
    // verify the exclusion survives folding/reopening and switching to another queued ask.
    const faces = () => [...host.querySelectorAll<HTMLElement>('.ca-askarchive-row .ca-checkbox-face')];
    const checks = () => [...host.querySelectorAll<HTMLInputElement>('.ca-askarchive-row input[type="checkbox"]')];
    expect(checks().map((c) => c.checked)).toEqual([true, true]);
    act(() => faces()[1].click());
    await settle();
    expect(checks().map((c) => c.checked)).toEqual([true, false]);
    expect(button(host)?.textContent).toBe('Archive 1 of 2 sessions');
    // Its worktree stays with it, so nothing is said of one.
    expect(terms()).toBe('At your click, Codealong archives checked sessions if still idle and unchanged. Conversations stay on disk to unarchive.');

    act(() => button(host)!.click());
    await settle();
    expect(button(host)?.textContent).toBe('Archiving…');
    expect(button(host)?.disabled).toBe(true);
    expect(engine.sent('bot_archive')).toEqual([{ bot: 'b-watch', ask: 'ask-a', keys: [s1.key] }]);

    act(() => land({ message: 'Archived “Mac disk cleanup”.', archived: [s1.key], already: [], kept: [] }));
    await settle();
    expect(readDraft(botAskDraftKey('b-watch', 'ask-a'))).toBe('');
    expect(host.querySelector('.ca-askarchive-note')?.textContent).toBe('Archived “Mac disk cleanup”.');
    expect(button(host)).toBeNull();
    expect(footButton(host, 'Dismiss').disabled).toBe(true);
  });

  it('keeps unchecked exclusions across folding and switching queued asks', async () => {
    const s1 = fx.session({ key: 'claude:claude:s1', title: 'Mac disk cleanup', status: 'idle', lastActivity: AT });
    const s2 = fx.session({ key: 'codex:codex:s2', title: 'Smoke test', status: 'idle', lastActivity: AT });
    const ask1 = asking([
      { key: s1.key, title: s1.title, reason: 'Done', at: AT },
      { key: s2.key, title: s2.title, reason: 'Done', at: AT },
    ]);
    const ask2: BotAsk = {
      id: 'ask-b',
      at: 3000,
      title: 'Other question',
      questions: [{ question: 'Ship today?', header: null, multiSelect: false, options: [{ label: 'Yes' }, { label: 'No' }] }],
    };
    engine.answer('bot_archive', { message: 'Archived “Mac disk cleanup”.', archived: [s1.key], already: [], kept: [] });
    const host = show(ask1, [s1, s2], { id: 'b-watch', name: 'Watch', asks: [ask1, ask2] } as unknown as BotItem);
    await settle();

    // Uncheck s2 by clicking the checkbox face.
    act(() => host.querySelectorAll<HTMLElement>('.ca-askarchive-row .ca-checkbox-face')[1].click());
    await settle();
    expect(button(host)?.textContent).toBe('Archive 1 of 2 sessions');

    // Fold and reopen the tray.
    act(() => host.querySelector<HTMLButtonElement>('.ca-approval-fold')!.click());
    await settle();
    expect(button(host)).toBeNull();
    act(() => host.querySelector<HTMLButtonElement>('.ca-approval-folded')!.click());
    await settle();
    expect(button(host)?.textContent).toBe('Archive 1 of 2 sessions');

    // Switch to the second queued ask and back (unmounts and remounts ActiveAskBody).
    act(() => host.querySelector<HTMLButtonElement>('.ca-botask-qrow')!.click());
    await settle();
    expect(button(host)).toBeNull();
    act(() => host.querySelector<HTMLButtonElement>('.ca-botask-qrow')!.click());
    await settle();
    expect(button(host)?.textContent).toBe('Archive 1 of 2 sessions');
    expect([...host.querySelectorAll<HTMLInputElement>('.ca-askarchive-row input[type="checkbox"]')].map((c) => c.checked)).toEqual([true, false]);

    // Archiving sends only the still-checked s1.
    act(() => button(host)!.click());
    await settle();
    expect(engine.sent('bot_archive')).toEqual([{ bot: 'b-watch', ask: 'ask-a', keys: [s1.key] }]);
  });

  it('marks sessions that became active, snoozed, or archived as stale and hides the button when none remain', async () => {
    const s1 = fx.session({ key: 'claude:claude:s1', title: 'Moved on', status: 'idle', lastActivity: AT + 500 });
    const s2 = fx.session({ key: 'claude:claude:s2', title: 'Snoozed', status: 'idle', lastActivity: AT, snoozedUntil: AT + 60_000 });

    const host = show(
      asking([
        { key: s1.key, title: s1.title, reason: 'Looks done', at: AT },
        { key: s2.key, title: s2.title, reason: 'Old branch', at: AT },
      ]),
      [s1, s2],
    );
    await settle();

    expect(host.querySelector('.ca-askarchive.is-stale')).not.toBeNull();
    expect([...host.querySelectorAll('.ca-askarchive-state')].map((el) => el.textContent)).toEqual(['Active since it asked', 'Snoozed']);
    expect(host.querySelector('.ca-askarchive-note')?.textContent).toBe('None of these sessions are still idle and unchanged.');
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

  it('archives sessions from a linked machine’s bot’s ask card and checks their live remote state', async () => {
    const dev = '9f8e7d6c5b';
    const remoteIdle = fx.session({ key: `@${dev}:claude:claude:s1`, title: 'Disk cleanup', status: 'idle', lastActivity: AT });
    const remoteBusy = fx.session({ key: `@${dev}:codex:codex:s2`, title: 'Active again', status: 'working', lastActivity: AT + 100 });
    const ask = asking([
      { key: 'claude:claude:s1', title: 'Disk cleanup', reason: 'Build moved', at: AT },
      { key: 'codex:codex:s2', title: 'Active again', reason: 'Looked done', at: AT },
    ]);
    let fail = true;
    engine.answer('bot_archive', () => {
      if (fail) throw new Error('Update Codealong on Mac mini to archive sessions from a bot’s ask there.');
      return { message: 'Archived “Disk cleanup”.', archived: ['claude:claude:s1'], already: [], kept: [] };
    });

    const host = show(ask, [remoteIdle, remoteBusy], { id: `@${dev}:b-watch`, name: 'Watch', asks: [ask] } as unknown as BotItem, null);
    await settle();

    // Live state resolves against the linked machine's board via BotWords (`ImagesFrom`).
    expect([...host.querySelectorAll('.ca-askarchive-state')].map((el) => el.textContent)).toEqual(['Working now']);
    expect(button(host)?.textContent).toBe('Archive session');
    expect(button(host)?.disabled).toBe(false);

    // An update-needed refusal from the remote machine surfaces on the card and leaves retry open.
    act(() => button(host)!.click());
    await settle();
    expect(host.querySelector('.ca-askarchive-note.is-error')?.textContent).toBe('Update Codealong on Mac mini to archive sessions from a bot’s ask there.');
    expect(engine.sent('bot_archive')).toEqual([{ bot: `@${dev}:b-watch`, ask: 'ask-a', keys: ['claude:claude:s1'] }]);
    expect(button(host)?.disabled).toBe(false);

    // Once the linked machine accepts it, the card settles cleanly.
    fail = false;
    act(() => button(host)!.click());
    await settle();
    expect(host.querySelector('.ca-askarchive-note')?.textContent).toBe('Archived “Disk cleanup”.');
    expect(button(host)).toBeNull();
  });
});
