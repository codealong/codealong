// @vitest-environment jsdom
import { afterEach, describe, expect, it } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import { createElement } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { askedSide, noteSide, showSides, startingSide } from '../side';
import { readDraft, sideDraft, writeDraft } from '../drafts';
import * as fx from '../testing/fixtures';
import type { Side, SideKept } from '../types';
import { Reply, SideReply } from './SessionReply';
import { prSides, SESSION_SIDES, SideStrip } from './SideStrip';

// OneLine measures layout with ResizeObserver, which jsdom omits.
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver;

let seq = 0;
const nextKey = () => `claude:test:side-scroll-${++seq}`;

const roots: Root[] = [];
const opened: string[] = [];

function mountStrip(sideKey: string) {
  opened.push(sideKey);
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  roots.push(root);
  act(() => root.render(createElement(SideStrip, { sideKey, words: SESSION_SIDES })));
  return host;
}

/** Gives `.ca-sidestrip-turns` a real scroll geometry in jsdom, which reports 0 for layout sizes. */
function makeScrollable(host: HTMLElement, scrollHeight = 800, clientHeight = 200): HTMLDivElement {
  const el = host.querySelector<HTMLDivElement>('.ca-sidestrip-turns');
  if (!el) throw new Error('expected .ca-sidestrip-turns');
  Object.defineProperty(el, 'scrollHeight', { configurable: true, get: () => scrollHeight });
  Object.defineProperty(el, 'clientHeight', { configurable: true, get: () => clientHeight });
  return el;
}

function keptOf(key: string, id: string, question: string, answer: string, answering = false): SideKept {
  const now = Date.now();
  return { id, key, title: question, startedAt: now - 60_000, lastAt: now - 30_000, turns: [{ question, answer, done: !answering }], answering };
}

afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  for (const key of opened.splice(0)) {
    act(() => {
      showSides(key, null);
      noteSide({ id: 'clear', key, turns: [], running: false, ended: true });
    });
  }
});

describe('SideStrip scrolling', () => {
  it('scrolls to the bottom when opening a kept side conversation', async () => {
    const key = nextKey();
    const past = [keptOf(key, 'past-1', 'First question?', 'Long answer.')];
    engine.answer('side_past', () => past);
    showSides(key, { kind: 'list' });
    const host = mountStrip(key);
    await settle();

    const el = makeScrollable(host, 900, 200);
    el.scrollTop = 0;

    act(() => showSides(key, { kind: 'past', id: 'past-1' }));
    expect(el.scrollTop).toBe(900);
  });

  it('scrolls to the bottom when switching between kept side conversations after scrolling up', async () => {
    const key = nextKey();
    const past = [
      keptOf(key, 'past-a', 'Question A?', 'Answer A.'),
      keptOf(key, 'past-b', 'Question B?', 'Answer B.'),
    ];
    engine.answer('side_past', () => past);
    showSides(key, { kind: 'past', id: 'past-a' });
    const host = mountStrip(key);
    await settle();

    const el = makeScrollable(host, 900, 200);
    // Scroll up in past-a.
    el.scrollTop = 100;
    act(() => void el.dispatchEvent(new Event('scroll')));

    // Opening past-b starts at the bottom again.
    act(() => showSides(key, { kind: 'past', id: 'past-b' }));
    expect(el.scrollTop).toBe(900);
  });

  it('scrolls back to the bottom when returning to an open side conversation after viewing earlier ones', async () => {
    const key = nextKey();
    const open: Side = { id: 'open-1', key, turns: [{ question: 'Why?', answer: 'Because.', done: true }], running: false, ended: false };
    engine.answer('side_get', () => open);
    const host = mountStrip(key);
    await settle();

    const el = makeScrollable(host, 900, 200);
    // Scroll up while reading the open one.
    el.scrollTop = 50;
    act(() => void el.dispatchEvent(new Event('scroll')));

    // Switch to the list: resets the shared scroller to the top, then back to the open one puts the end in view.
    act(() => showSides(key, { kind: 'list' }));
    expect(el.scrollTop).toBe(0);
    act(() => showSides(key, null));
    expect(el.scrollTop).toBe(900);
  });

  it('resets the list to the top after viewing a scrolled kept conversation', async () => {
    const key = nextKey();
    const past = [keptOf(key, 'past-long', 'Long one?', 'Lots of text.')];
    engine.answer('side_past', () => past);
    showSides(key, { kind: 'list' });
    const host = mountStrip(key);
    await settle();

    const el = makeScrollable(host, 900, 200);
    act(() => showSides(key, { kind: 'past', id: 'past-long' }));
    expect(el.scrollTop).toBe(900);

    act(() => showSides(key, { kind: 'list' }));
    expect(el.scrollTop).toBe(0);
  });

  it('scrolls to the bottom again when put back from a popped-out window', async () => {
    const key = nextKey();
    const open: Side = { id: 'open-pop', key, turns: [{ question: 'Popped?', answer: 'Yes.', done: true }], running: false, ended: false };
    engine.answer('side_get', () => open);
    const host = mountStrip(key);
    await settle();

    // Pop out: the strip unmounts above the box.
    act(() => engine.emit('side-windows', [key]));
    expect(host.querySelector('.ca-sidestrip-turns')).toBeNull();

    // Put back: remounts at the bottom (with scrollHeight readable once mounted, via prototype getter).
    const desc = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'scrollHeight');
    Object.defineProperty(HTMLElement.prototype, 'scrollHeight', { configurable: true, get: () => 750 });
    try {
      act(() => engine.emit('side-windows', []));
      const el = host.querySelector<HTMLDivElement>('.ca-sidestrip-turns');
      expect(el?.scrollTop).toBe(750);
    } finally {
      if (desc) Object.defineProperty(HTMLElement.prototype, 'scrollHeight', desc);
      else delete (HTMLElement.prototype as { scrollHeight?: number }).scrollHeight;
    }
  });

  it('follows a closed side conversation that is still answering unless the user scrolled up', async () => {
    const key = nextKey();
    const past = [keptOf(key, 'closing-1', 'Still working?', 'Part 1', true)];
    engine.answer('side_past', () => past);
    showSides(key, { kind: 'past', id: 'closing-1' });
    const host = mountStrip(key);
    await settle();

    let height = 600;
    const el = host.querySelector<HTMLDivElement>('.ca-sidestrip-turns')!;
    Object.defineProperty(el, 'scrollHeight', { configurable: true, get: () => height });
    Object.defineProperty(el, 'clientHeight', { configurable: true, get: () => 200 });

    // Re-open with scrollable geometry so it starts at the bottom.
    act(() => showSides(key, { kind: 'list' }));
    act(() => showSides(key, { kind: 'past', id: 'closing-1' }));
    expect(el.scrollTop).toBe(600);

    // More of the answer arrives: stays at the bottom.
    height = 850;
    act(() =>
      engine.emit('side', {
        id: 'closing-1',
        key,
        turns: [{ question: 'Still working?', answer: 'Part 1\nPart 2', done: false }],
        running: true,
        ended: false,
        closed: true,
      } satisfies Side),
    );
    expect(el.scrollTop).toBe(850);

    // User scrolls up to read: new chunks no longer pull it back down.
    el.scrollTop = 100;
    act(() => void el.dispatchEvent(new Event('scroll')));
    height = 1100;
    act(() =>
      engine.emit('side', {
        id: 'closing-1',
        key,
        turns: [{ question: 'Still working?', answer: 'Part 1\nPart 2\nPart 3', done: false }],
        running: true,
        ended: false,
        closed: true,
      } satisfies Side),
    );
    expect(el.scrollTop).toBe(100);
  });
});

describe('SideStrip queued actions and SessionReply side controls', () => {
  it('offers Send now, Edit, and Remove on queued turns and wires them to side_steer / side_unqueue', async () => {
    const key = nextKey();
    const open: Side = {
      id: 'side-q1',
      key,
      turns: [
        { id: 't1', question: 'First?', answer: 'Looking…', done: false },
        { id: 't2', question: 'Actually wait', answer: '', done: false },
      ],
      running: true,
      ended: false,
    };
    const steered: unknown[] = [];
    const unqueued: unknown[] = [];
    engine.answer('side_get', () => open);
    engine.answer('side_past', () => []);
    engine.answer('side_steer', (args: unknown) => {
      steered.push(args);
      return open;
    });
    engine.answer('side_unqueue', (args: unknown) => {
      unqueued.push(args);
      return 'Actually wait';
    });

    const host = mountStrip(key);
    await settle();

    const sendNow = host.querySelector<HTMLButtonElement>('.ca-sidestrip-sendnow');
    const edit = host.querySelector<HTMLButtonElement>('.ca-sidestrip-editheld');
    const remove = host.querySelector<HTMLButtonElement>('.ca-sidestrip-unqueue');
    expect(sendNow).not.toBeNull();
    expect(edit).not.toBeNull();
    expect(remove).not.toBeNull();

    // Send now invokes side_steer with the queued turn's stable id.
    act(() => sendNow!.click());
    await settle();
    expect(steered).toEqual([{ key, id: 't2' }]);

    // Edit removes from queue and loads the returned question into the side draft.
    writeDraft(sideDraft(key), '');
    act(() => edit!.click());
    await settle();
    expect(unqueued).toEqual([{ key, id: 't2' }]);
    expect(readDraft(sideDraft(key))).toBe('Actually wait');

    // Remove calls side_unqueue without touching the draft.
    writeDraft(sideDraft(key), 'existing');
    act(() => remove!.click());
    await settle();
    expect(unqueued).toHaveLength(2);
    expect(readDraft(sideDraft(key))).toBe('existing');

    // PR side strip does not show session-only queue buttons.
    const prKey = 'o/r#99';
    opened.push(prKey);
    engine.answer('side_get', () => ({ ...open, key: prKey }));
    const prHost = document.body.appendChild(document.createElement('div'));
    const prRoot = createRoot(prHost);
    roots.push(prRoot);
    act(() => prRoot.render(createElement(SideStrip, { sideKey: prKey, words: prSides({ number: 99 }, 'claude') })));
    await settle();
    expect(prHost.querySelector('.ca-sidestrip-sendnow')).toBeNull();
  });

  it('supports double Escape, ⌘., Stop button (returning queued prompts), and ⌃⏎ Send now in side composer', async () => {
    const key = nextKey();
    const s = fx.session({ key, live: true, status: 'working', hosted: true, steerable: true });
    const open: Side = {
      id: 'side-ctrl',
      key,
      turns: [
        { id: 't1', question: 'Check this?', answer: 'Checking', done: false },
        { id: 't2', question: 'Actually wait', answer: '', done: false },
      ],
      running: true,
      ended: false,
    };
    const stops: unknown[] = [];
    const cancels: unknown[] = [];
    const asks: unknown[] = [];
    engine.answer('side_get', () => open);
    engine.answer('side_past', () => []);
    engine.answer('side_windows', () => []);
    engine.answer('session_way', () => ({ kind: 'typed', app: 'Ghostty' }));
    engine.answer('session_cancel', (args: unknown) => {
      cancels.push(args);
      return 'Stopped.';
    });
    engine.answer('side_stop', (args: unknown) => {
      stops.push(args);
      return ['Actually wait'];
    });
    engine.answer('side_ask', (args: unknown) => {
      asks.push(args);
      return open;
    });

    opened.push(key);
    writeDraft(sideDraft(key), '');
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    roots.push(root);
    act(() => root.render(createElement(Reply, { session: s, terminal: 'Ghostty', onOpen: () => {} })));
    await settle();

    const box = host.querySelector<HTMLTextAreaElement>('textarea')!;
    expect(box).not.toBeNull();
    // Stop button replaces Ask while running and box is empty.
    const stopBtn = host.querySelector<HTMLButtonElement>('.ca-composer-send.is-stop');
    expect(stopBtn).not.toBeNull();

    // First Escape arms stop; second Escape calls side_stop (not session_cancel) and returns queued prompt to box!
    act(() => {
      box.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    });
    expect(host.querySelector('.ca-composer-note')?.textContent).toBe('Esc again stops its turn');
    expect(stops).toHaveLength(0);
    act(() => {
      box.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    });
    await settle();
    expect(stops).toEqual([{ key, from: null }]);
    expect(cancels).toHaveLength(0);
    expect(box.value).toBe('Actually wait');

    // Clear stopping by emitting ended/stopped update, then restart running to test ⌃⏎ Send now and ⌘.
    act(() => engine.emit('side', { ...open, running: false, turns: [{ id: 't1', question: 'Check this?', answer: 'Checking', done: true, error: 'Stopped.' }] } satisfies Side));
    act(() => engine.emit('side', open));
    await settle();

    // ⌃⏎ sends immediately (`now: true`), while plain ⏎ queues (`now: false`).
    act(() => {
      box.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', ctrlKey: true, bubbles: true, cancelable: true }));
    });
    await settle();
    expect(asks).toHaveLength(1);
    expect(asks[0]).toMatchObject({ key, text: 'Actually wait', now: true });

    // ⌘. while side conversation is open & idle must NOT cancel the main working session.
    act(() => engine.emit('side', { ...open, running: false, turns: [{ id: 't1', question: 'Check this?', answer: 'Done', done: true }] } satisfies Side));
    await settle();
    act(() => {
      window.dispatchEvent(new KeyboardEvent('keydown', { key: '.', metaKey: true, bubbles: true, cancelable: true }));
    });
    await settle();
    expect(cancels).toHaveLength(0);

    // ⌘. in a popped-out SideReply stops the side conversation (never the main session).
    const popKey = nextKey();
    const popSession = fx.session({ key: popKey, live: true, status: 'working', hosted: true });
    const popOpen: Side = { id: 'pop-1', key: popKey, turns: [{ id: 'p1', question: 'Pop?', answer: '', done: false }], running: true, ended: false };
    engine.answer('side_get', () => popOpen);
    opened.push(popKey);
    const popHost = document.body.appendChild(document.createElement('div'));
    const popRoot = createRoot(popHost);
    roots.push(popRoot);
    act(() =>
      popRoot.render(
        createElement(SideReply, {
          session: popSession,
          terminal: 'Ghostty',
          inWindow: { about: popSession.title, show: () => {}, putBack: () => {}, close: () => {} },
        }),
      ),
    );
    await settle();
    act(() => {
      window.dispatchEvent(new KeyboardEvent('keydown', { key: '.', metaKey: true, bubbles: true, cancelable: true }));
    });
    await settle();
    expect(stops).toContainEqual({ key: popKey, from: null });
    expect(cancels).toHaveLength(0);
  });
});

describe('a question just asked', () => {
  it('shows above the box at once, and after the open one’s turns, until the engine has it', async () => {
    const key = nextKey();
    act(() => startingSide(key, 'Why does the retry wait?'));
    const host = mountStrip(key);
    const asked = () => [...host.querySelectorAll('.ca-sidestrip-q')].map((q) => q.textContent);
    expect(asked()).toEqual(['Why does the retry wait?']);
    expect(host.querySelector('.ca-sidestrip-doing')?.textContent).toBe(SESSION_SIDES.starting);
    // The engine has it: it shows once, among the turns.
    const open: Side = { id: 'just-asked', key, turns: [{ question: 'Why does the retry wait?', answer: '', done: false }], running: true, ended: false };
    act(() => noteSide(open));
    expect(asked()).toEqual(['Why does the retry wait?']);
    // Another shows after what's there while it's on its way.
    act(() => startingSide(key, 'And the limit?'));
    expect(asked()).toEqual(['Why does the retry wait?', 'And the limit?']);
    // Its copy answers the one before meanwhile.
    act(() => noteSide({ ...open, turns: [{ ...open.turns[0], answer: 'So sends keep their order.' }] }));
    expect(asked()).toEqual(['Why does the retry wait?', 'And the limit?']);
    act(() => noteSide({ ...open, turns: [...open.turns, { question: 'And the limit?', answer: '', done: false }] }));
    expect(asked()).toEqual(['Why does the retry wait?', 'And the limit?']);
    // Taken, whatever the engine has told of yet, it stops waiting to be.
    act(() => startingSide(key, 'And then?'));
    act(() => askedSide(key, null));
    expect(asked()).toEqual(['Why does the retry wait?', 'And the limit?']);
    await settle();
  });
});
