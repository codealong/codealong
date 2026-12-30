// @vitest-environment jsdom
import { afterEach, beforeAll, describe, expect, it } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import { createElement, Fragment } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { writeDraft } from '../drafts';
import { noteSide } from '../side';
import { session } from '../testing/fixtures';
import type { QueuedMessage, Session } from '../types';
import { QueuedMessagesList, useQueuedMessages } from './QueuedMessages';
import { Reply } from './SessionReply';
import { queuedFor } from './ThreadRows';

beforeAll(() => {
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
});

const MIN = 60_000;
const HOUR = 60 * MIN;
const NOW = 1_700_000_000_000;

describe('queuedFor', () => {
  it('says how long a held message has waited, as running work does, and nothing in its first minute', () => {
    expect(queuedFor(NOW, NOW)).toBeNull();
    expect(queuedFor(NOW - 59_999, NOW)).toBeNull();
    expect(queuedFor(NOW - MIN, NOW)).toBe('1m');
    expect(queuedFor(NOW - 6 * MIN - 30_000, NOW)).toBe('6m');
    expect(queuedFor(NOW - 2 * HOUR, NOW)).toBe('2h');
    expect(queuedFor(NOW - (HOUR + 57 * MIN), NOW)).toBe('1h 57m');
    expect(queuedFor(NOW - 26 * HOUR, NOW)).toBe('1d 2h');
  });

  it('says nothing for a message with no time, or a window with no clock', () => {
    expect(queuedFor(0, NOW)).toBeNull();
    expect(queuedFor(NOW - HOUR, 0)).toBeNull();
  });
});

/** The list as a session's conversation draws it, with the window's clock at `now`. */
function Queue({ s, now }: { s: Session; now: number }) {
  const queue = useQueuedMessages(s);
  return createElement(QueuedMessagesList, { session: s, queue, now, answeredBelow: true });
}

const roots: Root[] = [];
afterEach(() => {
  for (const r of roots.splice(0)) act(() => r.unmount());
  document.body.innerHTML = '';
});

function mount(s: Session, now: number) {
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  roots.push(root);
  act(() => root.render(createElement(Queue, { s, now })));
  return { host, at: (later: number) => act(() => root.render(createElement(Queue, { s, now: later }))) };
}

describe('QueuedMessagesList', () => {
  it('says beside Queued how long each held message has waited, and goes on counting as the clock ticks', async () => {
    const news: QueuedMessage = {
      id: 'q-news',
      at: NOW - (HOUR + 57 * MIN),
      text: '[Codealong · PR news · not from your user]\n\nPR #12 in northwind: checks passed.',
      own: { said: 'PR #12 in northwind: checks passed.', glance: { about: 'pr', parts: [{ line: 'Checks passed' }] } },
    };
    const yours: QueuedMessage = { id: 'q-yours', at: NOW - 6 * MIN, text: 'Then run the atlas tests.' };
    const fresh: QueuedMessage = { id: 'q-fresh', at: NOW - 20_000, text: 'And the changelog.' };
    const s = session({ key: 'claude:claude:kestrel', status: 'working', live: true, steerable: true, queuedAt: fresh.at, queued: [news, yours, fresh] });
    const { host, at } = mount(s, NOW);
    await settle();

    const card = () => host.querySelector<HTMLElement>('.ca-msgcard-head > .ca-meta');
    const said = (id: string) => host.querySelector(`[data-prompt="queued:${id}"] .ca-thread-meta .ca-meta`)?.textContent;
    // Codealong's own, as its card, says how long in place of when; what it waits for stays its tooltip.
    expect(card()?.textContent).toBe('Queued 1h 57m');
    expect(card()?.title).toBe('Queued until its current step ends');
    // Yours say it ahead of what they wait for, and one held under a minute says only that it's queued.
    expect(said('q-yours')).toBe('Queued 6m, until its current step ends');
    expect(said('q-fresh')).toBe('Queued until its current step ends');

    at(NOW + 2 * MIN);
    expect(card()?.textContent).toBe('Queued 1h 59m');
    expect(said('q-yours')).toBe('Queued 8m, until its current step ends');
    expect(said('q-fresh')).toBe('Queued 2m, until its current step ends');
  });
});

describe('⌃⏎ in the empty reply box', () => {
  const first: QueuedMessage = { id: 'q-1', at: NOW - 2 * MIN, text: 'Then run the atlas tests.' };
  const second: QueuedMessage = { id: 'q-2', at: NOW - MIN, text: 'And the changelog.' };
  // Codealong's own and a schedule's, which aren't yours to send.
  const news: QueuedMessage = { id: 'q-news', at: NOW - 3 * MIN, text: '[Codealong · PR news · not from your user]\n\nChecks passed.', own: { said: 'Checks passed.', glance: { about: 'pr', parts: [{ line: 'Checks passed' }] } } };
  const sweep: QueuedMessage = { id: 'q-sweep', at: NOW - 3 * MIN, text: 'Run sweep.\n\nThis comes from the schedule “Weekday sweep”: 9:00.' };
  let n = 0;
  const held = (over: Partial<Session>): Session => {
    n += 1;
    return session({ key: `codex:codex:held-${n}`, harness: 'codex', account: 'codex', status: 'working', live: true, steerable: true, queuedAt: second.at, queued: [news, sweep, first, second], ...over });
  };

  /** The conversation's queue with its reply box, and what each steer waits on to go. */
  async function box(s: Session) {
    engine.answer('session_way', () => ({ kind: 'typed', app: 'Ghostty' }));
    engine.answer('side_get', () => null);
    engine.answer('side_windows', () => []);
    engine.answer('send_to_session', () => ({ message: 'Sent.', opened: false }));
    const asked: string[] = [];
    const ends: { go: () => void; fail: (why: string) => void }[] = [];
    engine.answer('session_steer', (a: { id: string }) => {
      asked.push(a.id);
      return new Promise<string>((res, rej) => ends.push({ go: () => res('Sent.'), fail: (why) => rej(new Error(why)) }));
    });
    writeDraft(s.key, '');
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    roots.push(root);
    act(() => root.render(createElement(Fragment, null, createElement(Queue, { s, now: NOW }), createElement(Reply, { session: s, terminal: 'Ghostty', onOpen: () => {} }))));
    await settle();
    const field = host.querySelector<HTMLTextAreaElement>('.ca-composer textarea')!;
    const press = async (init: KeyboardEventInit) => {
      act(() => void field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true, ...init })));
      await settle();
    };
    const queued = () => [...host.querySelectorAll('[data-prompt^="queued:"]')].map((el) => el.getAttribute('data-prompt')!.slice('queued:'.length));
    return { host, asked, ends, press, queued };
  }

  it('sends each of yours into the turn, oldest first, one once the one before it went', async () => {
    const { asked, ends, press, queued } = await box(held({}));
    await press({ ctrlKey: true });
    // Both leave the queue at once; pressed again meanwhile, nothing goes twice.
    expect(queued()).not.toContain('q-1');
    expect(queued()).not.toContain('q-2');
    await press({ ctrlKey: true });
    expect(asked).toEqual(['q-1']);
    act(() => ends[0].go());
    await settle();
    expect(asked).toEqual(['q-1', 'q-2']);
    act(() => ends[1].go());
    await settle();
    expect(asked).toEqual(['q-1', 'q-2']);
  });

  it('asks Claude Code once, whose own send-now sends all it holds', async () => {
    const { asked, ends, press, queued } = await box(held({ key: 'claude:claude:held-at-once', harness: 'claude', account: 'claude' }));
    await press({ ctrlKey: true });
    act(() => ends[0].go());
    await settle();
    expect(asked).toEqual(['q-1']);
    expect(queued()).not.toContain('q-2');
    // One Codealong runs itself holds them in Codealong, which sends the one it's asked for.
    const hosted = await box(held({ key: 'claude:claude:held-hosted', harness: 'claude', account: 'claude', hosted: true }));
    await hosted.press({ ctrlKey: true });
    act(() => hosted.ends[0].go());
    await settle();
    expect(hosted.asked).toEqual(['q-1', 'q-2']);
  });

  it('leaves the rest queued when one doesn’t go, and says why in the box', async () => {
    const { host, asked, ends, press, queued } = await box(held({}));
    await press({ ctrlKey: true });
    act(() => ends[0].fail('Codex didn’t take it into the turn.'));
    await settle();
    expect(asked).toEqual(['q-1']);
    expect(queued()).toEqual(expect.arrayContaining(['q-1', 'q-2']));
    expect(host.querySelector('.ca-composer-note.is-error')?.textContent).toBe('Codex didn’t take it into the turn.');
  });

  it('sends what’s written instead when there is some, and nothing on ⏎ or where the turn can’t take it', async () => {
    const s = held({});
    const typed = await box(s);
    const set = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')!.set!;
    const field = typed.host.querySelector<HTMLTextAreaElement>('.ca-composer textarea')!;
    act(() => {
      set.call(field, 'Stop at the first failure.');
      field.dispatchEvent(new Event('input', { bubbles: true }));
    });
    await typed.press({ ctrlKey: true });
    expect(typed.asked).toEqual([]);
    expect(engine.sent('send_to_session').at(-1)).toMatchObject({ key: s.key, text: 'Stop at the first failure.', now: true });

    const plain = await box(held({}));
    await plain.press({});
    expect(plain.asked).toEqual([]);
    const later = await box(held({ steerable: false }));
    await later.press({ ctrlKey: true });
    expect(later.asked).toEqual([]);
    const others = await box(held({ queued: [news, sweep] }));
    await others.press({ ctrlKey: true });
    expect(others.asked).toEqual([]);
  });

  it('leaves them alone while the box is a side conversation’s, and the bolt doesn’t offer it then', async () => {
    const s = held({});
    const { host, asked, press } = await box(s);
    const bolt = () => host.querySelector<HTMLButtonElement>('[data-prompt="queued:q-1"] .ca-thread-sendnow')!.title;
    expect(bolt()).toContain('in the empty box sends all you have queued');
    act(() => noteSide({ id: 'side-1', key: s.key, turns: [{ id: 't1', question: 'Why?', answer: '', done: false }], running: true, ended: false }));
    await settle();
    expect(bolt()).not.toContain('in the empty box');
    await press({ ctrlKey: true });
    expect(asked).toEqual([]);
  });
});
