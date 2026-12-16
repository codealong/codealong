// @vitest-environment jsdom
import { afterEach, beforeAll, describe, expect, it } from 'vitest';
import { act, settle } from '../testing/dom';
import { createElement } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { session } from '../testing/fixtures';
import type { QueuedMessage, Session } from '../types';
import { QueuedMessagesList, useQueuedMessages } from './QueuedMessages';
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
