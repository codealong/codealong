// @vitest-environment jsdom
import { act, engine, settle } from '../testing/dom';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, describe, expect, it } from 'vitest';
import { board as makeBoard, lane as makeLane, session as makeSession } from '../testing/fixtures';
import type { ArchivedPage, ArchivedQuery } from '../types';
import { Peek } from './Peek';

if (typeof globalThis.ResizeObserver === 'undefined') {
  globalThis.ResizeObserver = class ResizeObserver {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
}

let root: Root | null = null;
afterEach(() => {
  if (root) act(() => root?.unmount());
  root = null;
  document.body.replaceChildren();
});

describe('Peek kept window archived session lookup', () => {
  it('resolves an archived kept session on demand instead of marking it gone', async () => {
    const lane = makeLane({ id: '/p/northwind', project: 'Northwind', sessions: [] });
    const archSession = makeSession({ key: 'claude:claude:arch-kept', title: 'Archived kept note', archived: true });

    engine.answer('kept_session', () => 'claude:claude:arch-kept');
    engine.answer('get_board', () => makeBoard({ lanes: [lane], archivedCounts: { Northwind: 1 }, archivedRev: 1 }));
    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }) => {
      expect(args.query?.keys).toEqual(['claude:claude:arch-kept']);
      return { items: [{ lane, session: archSession }], total: 1 } satisfies ArchivedPage;
    });
    engine.answer('session_page', () => ({ items: [], before: null, after: 0, key: 'claude:claude:arch-kept' }));
    engine.answer('session_pending', () => null);
    engine.answer('side_get', () => null);
    engine.answer('side_past', () => []);
    engine.answer('desktop_pins', () => []);
    engine.answer('kept_ready', () => null);

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Peek kept />));
    await settle();
    await settle();

    expect(document.body.textContent).toContain('Archived kept note');
    expect(document.body.textContent).not.toContain('isn’t on the board any more');
    expect(engine.sent('archived_sessions')).toHaveLength(1);
  });

  it('shows the gone message and calls kept_ready when a kept session is missing from both board and archive', async () => {
    const lane = makeLane({ id: '/p/northwind', project: 'Northwind', sessions: [] });
    engine.answer('kept_session', () => 'claude:claude:missing');
    engine.answer('get_board', () => makeBoard({ lanes: [lane], archivedCounts: {}, archivedRev: 1 }));
    engine.answer('archived_sessions', () => ({ items: [], total: 0 }) satisfies ArchivedPage);
    engine.answer('desktop_pins', () => []);
    engine.answer('kept_ready', () => null);

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Peek kept />));
    await settle();
    await settle();

    expect(document.body.textContent).toContain('isn’t on the board any more');
    expect(engine.sent('kept_ready').length).toBeGreaterThanOrEqual(1);
  });
});
