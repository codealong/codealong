// @vitest-environment jsdom
import { act, engine, settle } from '../testing/dom';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, describe, expect, it } from 'vitest';
import { board as makeBoard, deviceView, devicesView, lane as makeLane, session as makeSession } from '../testing/fixtures';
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

  it('waits while an on-demand peer is offline and recovers automatically when it reconnects', async () => {
    const remoteLane = makeLane({ id: '@mini:/p/northwind', project: 'Northwind', sessions: [] });
    const remoteArch = makeSession({ key: '@mini:claude:claude:arch-remote', title: 'Remote kept task', archived: true });
    const mkDevices = (online: boolean, archivedRev: number) =>
      devicesView({
        devices: [
          deviceView({
            key: 'mini-key',
            short: 'mini',
            name: 'Mini',
            color: 'green',
            online,
            via: online ? 'tailscale' : null,
            remoteControl: true,
            app: '0.40.0',
            archivedCounts: { Northwind: 1 },
            archivedOnDemand: true,
            archivedRev,
          }),
        ],
      });

    let devs = mkDevices(false, 1);
    engine.answer('kept_session', () => '@mini:claude:claude:arch-remote');
    engine.answer('get_board', () => makeBoard({ lanes: [], archivedCounts: {}, archivedRev: 1 }));
    engine.answer('devices', () => devs);
    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }) => {
      expect(args.query?.keys).toEqual(['@mini:claude:claude:arch-remote']);
      return { items: [{ lane: remoteLane, session: remoteArch }], total: 1 } satisfies ArchivedPage;
    });
    engine.answer('session_page', () => ({ items: [], before: null, after: 0, key: '@mini:claude:claude:arch-remote' }));
    engine.answer('session_pending', () => null);
    engine.answer('side_get', () => null);
    engine.answer('side_past', () => []);
    engine.answer('desktop_pins', () => []);
    engine.answer('kept_ready', () => null);

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Peek kept />));
    await settle();
    await settle();

    // While Mini is offline, the kept window must NOT permanently mark the session gone.
    expect(document.body.textContent).toContain('Waiting for Mini to reconnect');
    expect(document.body.textContent).not.toContain('isn’t on the board any more');
    expect(engine.sent('archived_sessions')).toHaveLength(0);

    // When Mini comes back online, Peek retries automatically and opens the archived session.
    devs = mkDevices(true, 2);
    act(() => engine.emit('devices', devs));
    await settle();
    await settle();

    expect(document.body.textContent).toContain('Remote kept task');
    expect(engine.sent('archived_sessions')).toHaveLength(1);
  });

  it('keeps transient archived_sessions errors retryable instead of marking the kept session gone', async () => {
    const lane = makeLane({ id: '/p/northwind', project: 'Northwind', sessions: [] });
    const archSession = makeSession({ key: 'claude:claude:arch-flaky', title: 'Recovered kept task', archived: true });
    let fail = true;

    engine.answer('kept_session', () => 'claude:claude:arch-flaky');
    engine.answer('get_board', () => makeBoard({ lanes: [lane], archivedCounts: { Northwind: 1 }, archivedRev: 1 }));
    engine.answer('archived_sessions', () => {
      if (fail) throw new Error('temporary rpc failure');
      return { items: [{ lane, session: archSession }], total: 1 } satisfies ArchivedPage;
    });
    engine.answer('session_page', () => ({ items: [], before: null, after: 0, key: 'claude:claude:arch-flaky' }));
    engine.answer('session_pending', () => null);
    engine.answer('side_get', () => null);
    engine.answer('side_past', () => []);
    engine.answer('desktop_pins', () => []);
    engine.answer('kept_ready', () => null);

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Peek kept />));
    await settle();
    await settle();

    expect(document.body.textContent).toContain('Couldn’t load this archived session right now.');
    expect(document.body.textContent).not.toContain('isn’t on the board any more');

    fail = false;
    const retryBtn = [...document.querySelectorAll('button')].find((b) => b.textContent === 'Retry');
    expect(retryBtn).toBeDefined();
    act(() => retryBtn?.click());
    await settle();
    await settle();

    expect(document.body.textContent).toContain('Recovered kept task');
  });

  it('does not cancel an in-flight kept archived lookup when an unrelated peer changes lanes', async () => {
    const remoteLane = makeLane({ id: '@mini:/p/northwind', project: 'Northwind', sessions: [] });
    const remoteArch = makeSession({ key: '@mini:claude:claude:arch-slow', title: 'Slow remote kept task', archived: true });
    const otherLane = makeLane({ id: '@studio:/p/other', project: 'Other', sessions: [] });
    const mkDevices = (lanes: ReturnType<typeof makeLane>[]) =>
      devicesView({
        devices: [
          deviceView({
            key: 'mini-key',
            short: 'mini',
            name: 'Mini',
            online: true,
            via: 'tailscale',
            archivedCounts: { Northwind: 1 },
            archivedOnDemand: true,
            archivedRev: 1,
          }),
          deviceView({ key: 'studio-key', short: 'studio', name: 'Studio', online: true, via: 'tailscale' }),
        ],
        lanes,
      });

    let resolveLookup: (page: ArchivedPage) => void = () => {};
    let lookupCalls = 0;
    engine.answer('kept_session', () => '@mini:claude:claude:arch-slow');
    engine.answer('get_board', () => makeBoard({ lanes: [], archivedCounts: {}, archivedRev: 1 }));
    engine.answer('devices', () => mkDevices([]));
    engine.answer('archived_sessions', () => {
      lookupCalls += 1;
      return new Promise<ArchivedPage>((resolve) => {
        resolveLookup = resolve;
      });
    });
    engine.answer('session_page', () => ({ items: [], before: null, after: 0, key: '@mini:claude:claude:arch-slow' }));
    engine.answer('session_pending', () => null);
    engine.answer('side_get', () => null);
    engine.answer('side_past', () => []);
    engine.answer('desktop_pins', () => []);
    engine.answer('kept_ready', () => null);

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Peek kept />));
    await settle();
    expect(lookupCalls).toBe(1);

    // Unrelated peer lane churn must not re-fire or cancel the in-flight lookup.
    act(() => engine.emit('devices', mkDevices([otherLane])));
    await settle();
    expect(lookupCalls).toBe(1);

    resolveLookup({ items: [{ lane: remoteLane, session: remoteArch }], total: 1 });
    await settle();
    await settle();
    expect(document.body.textContent).toContain('Slow remote kept task');
  });

  it('retries automatically when an already-online feed v36/v37 peer publishes its first archive count after an empty lookup', async () => {
    const remoteLane = makeLane({ id: '@mini:/p/northwind', project: 'Northwind', sessions: [] });
    const remoteArch = makeSession({ key: '@mini:claude:claude:v36-arch', title: 'Feed v36 kept task', archived: true });
    // Feed v36/v37 peer: `archivedOnDemand: true`, `archivedRev` stays 0 (not sent by peer).
    const mkDevices = (archivedCounts: Record<string, number>) =>
      devicesView({
        devices: [
          deviceView({
            key: 'mini-key',
            short: 'mini',
            name: 'Mini',
            online: true,
            via: 'tailscale',
            archivedOnDemand: true,
            archivedRev: 0,
            archivedCounts,
          }),
        ],
      });

    let populated = false;
    engine.answer('kept_session', () => '@mini:claude:claude:v36-arch');
    engine.answer('get_board', () => makeBoard({ lanes: [], archivedCounts: {}, archivedRev: 1 }));
    engine.answer('devices', () => mkDevices({}));
    engine.answer('archived_sessions', () =>
      populated ? ({ items: [{ lane: remoteLane, session: remoteArch }], total: 1 } satisfies ArchivedPage) : ({ items: [], total: 0 } satisfies ArchivedPage),
    );
    engine.answer('session_page', () => ({ items: [], before: null, after: 0, key: '@mini:claude:claude:v36-arch' }));
    engine.answer('session_pending', () => null);
    engine.answer('side_get', () => null);
    engine.answer('side_past', () => []);
    engine.answer('desktop_pins', () => []);
    engine.answer('kept_ready', () => null);

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Peek kept />));
    await settle();
    await settle();
    expect(document.body.textContent).toContain('isn’t on the board any more');
    expect(engine.sent('archived_sessions')).toHaveLength(1);

    // Peer later publishes its first archive count while `archivedRev` stays 0: Peek retries and opens it.
    populated = true;
    act(() => engine.emit('devices', mkDevices({ Northwind: 1 })));
    await settle();
    await settle();
    expect(document.body.textContent).toContain('Feed v36 kept task');
    expect(engine.sent('archived_sessions')).toHaveLength(2);
  });

  it('keeps an ordinary Peek open on a confirmed move approval and follows the copy on a later board update', async () => {
    const src = makeSession({
      key: 'claude:claude:peek-move-src',
      title: 'Draft client reply',
      account: 'claude',
      harness: 'claude',
      status: 'needs',
      live: true,
    });
    const copy = makeSession({
      key: 'codex:codex-work:peek-move-copy',
      title: 'Draft client replies',
      account: 'codex-work',
      harness: 'codex',
      status: 'working',
      live: true,
    });
    const laneBefore = makeLane({ id: '/p/northwind', project: 'Northwind', sessions: [src] });
    const boardBefore = makeBoard({ lanes: [laneBefore], rev: 1 });
    const boardAfter = makeBoard({ lanes: [makeLane({ id: '/p/northwind', project: 'Northwind', sessions: [copy] })], rev: 2 });

    engine.answer('get_board', () => boardBefore);
    engine.answer('session_page', (args: { key?: string }) => ({ items: [], before: null, after: 0, key: args.key ?? src.key }));
    engine.answer('session_pending', (args: { key?: string }) =>
      args.key === src.key
        ? {
            id: 'move:1',
            label: 'Move to codex-work',
            input: 'Read the work Gmail thread.',
            cannot: null,
            moveTo: { account: 'codex-work', harness: 'Codex', escalates: false, native: false },
          }
        : null,
    );
    engine.answer('session_way', () => ({ kind: 'typed', app: 'Ghostty' }));
    engine.answer('device_start_options', () => ({ accounts: [], codexProjects: [], claudeModels: [] }));
    engine.answer('session_answer', () => ({
      message: 'Moved “Draft client reply” to codex-work (Codex): it goes on in Codealong.',
      moved: true,
      key: copy.key,
    }));
    engine.answer('side_get', () => null);
    engine.answer('side_past', () => []);
    engine.answer('desktop_pins', () => []);
    engine.answer('peek_ready', () => null);
    engine.answer('peek_hide', () => null);
    engine.answer('peek_open', () => null);
    engine.answer('peek_fit', () => null);

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Peek />));
    await settle();
    act(() =>
      engine.emit('peek-open', {
        id: 1,
        lane: laneBefore,
        session: src,
        terminal: 'Ghostty',
        apps: boardBefore.apps,
        theme: 'system',
        zoom: 100,
        room: 600,
        below: true,
        focus: true,
        rename: false,
      }),
    );
    await settle();
    await settle();

    const moveBtn = [...document.querySelectorAll('.ca-composer.is-approval .ca-composer-foot button')].find((b) =>
      b.textContent?.includes('Move'),
    );
    expect(moveBtn).toBeDefined();
    act(() => (moveBtn as HTMLElement).click());
    await settle();
    await settle();

    // Ordinary Peek with an empty draft must NOT hide itself while following an in-place move.
    expect(engine.sent('peek_hide')).toHaveLength(0);

    // Later board update removes the archived source and adds the destination copy: Peek opens it.
    act(() => engine.emit('board', { rev: boardAfter.rev, full: boardAfter }));
    await settle();
    await settle();
    expect(engine.sent('peek_open')).toHaveLength(1);
    expect(engine.sent('peek_open')[0]).toMatchObject({ key: copy.key });
    expect(engine.sent('peek_hide')).toHaveLength(0);
  });

  it('points its tail at the bot’s face it opened from, in the room kept for it, until it’s dragged away', async () => {
    const s = makeSession({ key: 'claude:claude:bot-face', title: 'Security obligations', live: true, emblem: { emoji: '🛡️', name: 'Security obligations' } });
    const lane = makeLane({ id: '/p/northwind', project: 'Northwind', sessions: [s] });
    const board = makeBoard({ lanes: [lane], rev: 1 });
    engine.answer('get_board', () => board);
    engine.answer('session_page', () => ({ items: [], before: null, after: 0, key: s.key }));
    for (const cmd of ['session_pending', 'side_get', 'peek_ready', 'peek_fit', 'peek_drag', 'peek_focus']) engine.answer(cmd, () => null);
    engine.answer('side_past', () => []);
    engine.answer('desktop_pins', () => []);
    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Peek />));
    await settle();
    const opening = { lane, session: s, terminal: 'Ghostty', apps: board.apps, theme: 'system', zoom: 100, room: 600, focus: true, rename: false };
    const peekRoot = () => document.querySelector<HTMLElement>('.ca-peek-root')!;
    const tail = () => document.querySelector<HTMLElement>('.ca-peek-tail');

    act(() => engine.emit('peek-open', { ...opening, id: 1, below: true, tail: 64 }));
    await settle();
    expect(tail()?.style.left).toBe('64px');
    // The room toward the face is the tail's, and the header leaves out the picture the face shows.
    expect(peekRoot().style.padding).toBe('12px 20px 32px');
    expect(peekRoot().classList.contains('is-from-face')).toBe(true);
    // Over the face, its tail is at its foot, in the room there.
    act(() => engine.emit('peek-open', { ...opening, id: 2, below: false, tail: 400 }));
    await settle();
    expect(tail()?.style.left).toBe('400px');
    expect(peekRoot().style.padding).toBe('32px 20px 12px');
    // Dragged by its header, it's going somewhere else: the tail goes.
    const head = document.querySelector<HTMLElement>('.ca-sessinsp-head')!;
    const pointer = (type: string, x: number) => new MouseEvent(type, { bubbles: true, button: 0, buttons: 1, screenX: x, screenY: 100 });
    act(() => void head.dispatchEvent(pointer('pointerdown', 100)));
    act(() => void head.dispatchEvent(pointer('pointermove', 140)));
    await settle();
    expect(engine.sent('peek_drag')).toHaveLength(1);
    expect(tail()).toBeNull();
    // Opened any other way, it has none, and the room toward the bar is as ever.
    act(() => engine.emit('peek-open', { ...opening, id: 3, below: true }));
    await settle();
    expect(tail()).toBeNull();
    expect(peekRoot().style.padding).toBe('8px 20px 32px');
    expect(peekRoot().classList.contains('is-from-face')).toBe(false);
  });
});
