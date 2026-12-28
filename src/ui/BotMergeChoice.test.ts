// @vitest-environment jsdom
import { afterEach, describe, expect, it } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import { createElement } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { botAskDraftKey, selectBotAsk } from '../botConversation';
import { writeDraft } from '../drafts';
import * as fx from '../testing/fixtures';
import type { AskMerge, BotAsk, BotItem } from '../types';
import { BotAskOver } from './BotAsk';

// A bot's ask whose choice merges a PR (BotMergeChoice.tsx in BotAsk.tsx's tray): the merge is a
// card of its own with Codealong's words and its own button, which alone asks the engine to merge
// (calls.rs `bot_merge`); the other choices answer as any ask's do, and Answer never sends it.

let root: Root | null = null;
afterEach(() => {
  act(() => root?.unmount());
  root = null;
  selectBotAsk('b-rel', null);
  writeDraft(botAskDraftKey('b-rel', 'ask-m'), '');
});

const HEAD = '1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d';

/** Each test's own PR number: the card's box read is kept a minute per PR (`mergeBoxSoon`). */
function asking(number: number, more: Partial<AskMerge> = {}): BotAsk {
  const merge: AskMerge = { option: 'Merge now', repo: 'northwind/web', number, title: 'Add teams', head: HEAD, method: 'squash', ...more };
  return {
    id: 'ask-m',
    at: 1000,
    title: `Merge #${number}?`,
    questions: [{ question: `#${number} is approved and green. Merge it now?`, header: null, multiSelect: false, options: [{ label: 'Merge now', description: 'Codealong squash-merges it.' }, { label: 'Wait' }] }],
    merge,
  };
}

const session = fx.session({ key: 'claude:claude:rel', bot: { id: 'b-rel', slug: 'release', name: 'Release', n: 3, current: true, paused: false } });
const botWith = (ask: BotAsk) => ({ id: 'b-rel', name: 'Release', asks: [ask] }) as unknown as BotItem;

function box(state: string, head = HEAD) {
  return { id: 'PR_12', title: 'Add teams', head, state, draft: false };
}

function show(ask: BotAsk): HTMLElement {
  const host = document.body.appendChild(document.createElement('div'));
  root = createRoot(host);
  act(() => root!.render(createElement(BotAskOver, { bot: botWith(ask), session, now: 5000 })));
  return host;
}

const button = (host: HTMLElement) => host.querySelector<HTMLButtonElement>('.ca-botmerge-go');
const footButton = (host: HTMLElement, words: string) => [...host.querySelectorAll<HTMLButtonElement>('.ca-composer-foot button')].find((b) => b.textContent?.includes(words))!;

describe('a bot’s ask that merges a PR', () => {
  it('sets its merge apart in Codealong’s words, with its own button', async () => {
    engine.answer('merge_box', box('OPEN'));
    const host = show(asking(12));
    await settle();
    const card = host.querySelector('.ca-botmerge')!;
    expect(card.querySelector('.ca-botmerge-option')?.textContent).toBe('Merge now');
    expect(card.querySelector('.ca-botmerge-tag')?.textContent).toBe('Merges a PR');
    expect(card.querySelector('.ca-botmerge-title')?.textContent).toBe('Add teams');
    expect(card.querySelector('.ca-botmerge-what')?.textContent).toBe('northwind/web#12 at 1a2b3c4 · Squash and merge');
    expect(button(host)?.textContent).toBe('Squash and merge #12');
    // It isn't one of the choices a pick and Answer send.
    expect([...host.querySelectorAll('.ca-question-choice')].map((c) => c.textContent)).toEqual(['Wait']);
    expect(engine.sent('merge_box')).toEqual([{ repo: 'northwind/web', number: 12 }]);
  });

  it('merges at its click alone, says so, and stays shown until the board drops the ask', async () => {
    engine.answer('merge_box', box('OPEN'));
    let land: (v: unknown) => void = () => {};
    engine.answer('bot_merge', () => new Promise((resolve) => (land = resolve)));
    const host = show(asking(13));
    await settle();
    act(() => button(host)!.click());
    await settle();
    expect(button(host)?.textContent).toBe('Merging…');
    expect(button(host)?.disabled).toBe(true);
    expect(host.querySelector('.ca-composer-note')?.textContent).toBe('Asking GitHub…');
    expect(engine.sent('bot_merge')).toEqual([{ bot: 'b-rel', ask: 'ask-m', head: HEAD }]);
    act(() => land({ message: 'Merged #13 as 9f8e7d6.', repo: 'northwind/web', number: 13, merged: true, queued: false, commit: '9f8e7d6c5b' }));
    await settle();
    expect(host.querySelector('.ca-botmerge-note')?.textContent).toBe('Merged #13 as 9f8e7d6.');
    expect(button(host)).toBeNull();
    expect(footButton(host, 'Dismiss').disabled).toBe(true);
    expect(engine.sent('bot_op')).toEqual([]);
  });

  it('says why it was refused, and can be tried again or answered otherwise', async () => {
    engine.answer('merge_box', box('OPEN'));
    engine.answer('bot_merge', () => {
      throw new Error('#14 still needs an approving review. Nothing was merged.');
    });
    const host = show(asking(14));
    await settle();
    act(() => button(host)!.click());
    await settle();
    const note = host.querySelector('.ca-botmerge-note.is-error');
    expect(note?.textContent).toBe('#14 still needs an approving review. Nothing was merged.');
    expect(button(host)?.disabled).toBe(false);
    act(() => button(host)!.click());
    await settle();
    expect(engine.sent('bot_merge')).toHaveLength(2);
    // Another choice answers as any ask's does, without the merge.
    act(() => host.querySelector<HTMLButtonElement>('.ca-question-choice')!.click());
    act(() => footButton(host, 'Answer').click());
    await settle();
    expect(engine.sent('bot_op')).toEqual([{ op: { op: 'answer', id: 'b-rel', ask_id: 'ask-m', at: 1000, answers: { '#14 is approved and green. Merge it now?': ['Wait'] } }, face: null }]);
  });

  it('says so in place of its button once the PR has merged or moved on', async () => {
    engine.answer('merge_box', box('MERGED'));
    let host = show(asking(15));
    await settle();
    expect(host.querySelector('.ca-botmerge.is-stale .ca-botmerge-note')?.textContent).toBe('#15 has merged since it asked.');
    expect(button(host)).toBeNull();
    act(() => root?.unmount());
    engine.answer('merge_box', box('OPEN', '9f8e7d6c5b4a'));
    host = show(asking(16));
    await settle();
    expect(host.querySelector('.ca-botmerge-note')?.textContent).toBe('#16 has moved on to 9f8e7d6 since it asked at 1a2b3c4.');
    expect(button(host)).toBeNull();
  });

  it('leaves a linked machine’s bot’s merge to that machine', async () => {
    engine.answer('merge_box', box('OPEN'));
    const host = document.body.appendChild(document.createElement('div'));
    root = createRoot(host);
    act(() => root!.render(createElement(BotAskOver, { bot: { id: '@9f8e7d6c5b:b-rel', name: 'Release', asks: [asking(18)] } as unknown as BotItem, now: 5000 })));
    await settle();
    expect(host.querySelector('.ca-botmerge-note')?.textContent).toBe('Its machine merges it: pick it in Codealong there.');
    expect(button(host)).toBeNull();
  });

  it('reads the box again for an ask about the PR at another head', async () => {
    engine.answer('merge_box', box('OPEN'));
    let host = show(asking(19));
    await settle();
    expect(button(host)).not.toBeNull();
    act(() => root?.unmount());
    // The bot asks again within the minute, at the commit pushed since.
    const later = '9f8e7d6c5b4a39281706f5e4d3c2b1a098765432';
    engine.answer('merge_box', box('OPEN', later));
    host = show(asking(19, { head: later }));
    await settle();
    expect(host.querySelector('.ca-botmerge-note')).toBeNull();
    expect(button(host)?.textContent).toBe('Squash and merge #19');
    expect(engine.sent('merge_box')).toHaveLength(2);
  });

  it('offers the queue where the base merges through one', async () => {
    engine.answer('merge_box', box('OPEN'));
    const host = show(asking(17, { method: null, queue: true }));
    await settle();
    expect(button(host)?.textContent).toBe('Add #17 to the merge queue');
    expect(host.querySelector('.ca-botmerge-what')?.textContent).toBe('northwind/web#17 at 1a2b3c4 · Through its merge queue');
  });

  it('advances the queue on plain merge click in triage queues, and on ⌘-click in Sessions', async () => {
    engine.answer('merge_box', box('OPEN'));
    engine.answer('bot_merge', () => ({ message: 'Merged #20 as 9f8e7d6.', repo: 'northwind/web', number: 20, merged: true, queued: false, commit: '9f8e7d6c5b' }));
    const done: string[] = [];

    // Triage queue: plain click on Merge settles the last ask and advances.
    let host = document.body.appendChild(document.createElement('div'));
    root = createRoot(host);
    act(() =>
      root!.render(
        createElement(BotAskOver, {
          bot: botWith(asking(20)),
          session,
          now: 5000,
          advance: { onDone: (s) => done.push(s), hasNext: true, promptsAdvance: true },
        }),
      ),
    );
    await settle();
    act(() => button(host)!.click());
    await settle();
    expect(done).toEqual(['Merged #20 as 9f8e7d6.']);

    // Sessions: plain click stays (showing the merged note), while ⌘-click advances.
    act(() => root?.unmount());
    host.remove();
    engine.answer('bot_merge', () => ({ message: 'Merged #21 as 8e7d6c5.', repo: 'northwind/web', number: 21, merged: true, queued: false, commit: '8e7d6c5b4a' }));
    host = document.body.appendChild(document.createElement('div'));
    root = createRoot(host);
    act(() =>
      root!.render(
        createElement(BotAskOver, {
          bot: botWith(asking(21)),
          session,
          now: 5000,
          advance: { onDone: (s) => done.push(s), hasNext: true, promptsAdvance: false },
        }),
      ),
    );
    await settle();
    expect(button(host)?.title).toContain('⌘-click also goes on to the next');
    act(() => void button(host)!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, metaKey: true })));
    await settle();
    expect(done).toEqual(['Merged #20 as 9f8e7d6.', 'Merged #21 as 8e7d6c5.']);
  });

  it('keeps the merge outcome visible on the card when merging the first of two open asks in a triage queue', async () => {
    engine.answer('merge_box', box('OPEN'));
    engine.answer('bot_merge', () => ({ message: 'Merged #22 as 7d6c5b4.', repo: 'northwind/web', number: 22, merged: true, queued: false, commit: '7d6c5b4a39' }));
    const done: string[] = [];
    const secondAsk: BotAsk = {
      id: 'ask-second',
      at: 2000,
      title: 'Deploy after merge?',
      questions: [{ question: 'Deploy after merge?', header: null, multiSelect: false, options: [{ label: 'Yes' }, { label: 'Later' }] }],
    };
    const host = document.body.appendChild(document.createElement('div'));
    root = createRoot(host);
    act(() =>
      root!.render(
        createElement(BotAskOver, {
          bot: { id: 'b-rel', name: 'Release', asks: [asking(22), secondAsk] } as unknown as BotItem,
          session,
          now: 5000,
          advance: { onDone: (s) => done.push(s), hasNext: true, promptsAdvance: true },
        }),
      ),
    );
    await settle();
    act(() => button(host)!.click());
    await settle();
    expect(done).toEqual([]);
    expect(host.querySelector('.ca-botmerge-note')?.textContent).toBe('Merged #22 as 7d6c5b4.');
    expect(button(host)).toBeNull();
  });
});
