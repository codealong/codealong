// @vitest-environment jsdom
import { act, engine, settle } from '../testing/dom';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { CLICK_WAIT_MS } from '../bar';
import { botAskDraftKey } from '../botConversation';
import { writeDraft, writtenAnswers } from '../drafts';
import * as fx from '../testing/fixtures';
import type { BotAsk, BotItem, DesktopFeed, PeekShown, Session } from '../types';
import { bubbleWay, DesktopBot, FACE, type Room } from './DesktopBot';

const NOW = fx.NOW;
const S1 = 'claude:atlas:s1';

function botItem(over: Partial<BotItem> = {}): BotItem {
  return { id: 'b1', slug: 'security', name: 'Security', prompt: 'Keep watch.', folder: '', account: '', freshAfter: '1d', paused: false, may: { send: true, start: true, wake: false }, createdAt: 0, updatedAt: 0, n: 2, waiting: 0, triggers: [], past: [], runs: [], notes: '/n.md', session: S1, face: { emoji: '🛡️', name: 'shield robot' }, ...over };
}

const ASK: BotAsk = { id: 'ask-1', at: NOW - 60_000, title: 'Rotate the staging key?', questions: [{ question: 'Rotate the staging key now?', options: [{ label: 'Yes' }, { label: 'Not yet' }] }] };

/** The bot's card's feed: its session `s1`, idle, and a helper of it at `helper`. */
function feedOf(bot: BotItem | null, helper: Partial<Session> = {}): DesktopFeed {
  const own = fx.session({ key: S1, title: 'Security', status: 'idle', bot: { id: 'b1', slug: 'security', name: 'Security', n: 2, current: true } });
  const help = fx.session({ key: 'claude:atlas:h1', title: 'Check the advisories', status: 'idle', helper: { parent: S1, report: true }, ...helper });
  return {
    pin: { ref: 'bot', key: 'b1' },
    title: 'Security',
    loading: false,
    generatedAt: NOW,
    theme: 'light',
    showKeys: false,
    terminal: 'Terminal',
    editor: '',
    editorId: '',
    editors: [],
    lanes: bot?.session ? [fx.lane({ id: '/r/atlas', sessions: [own, help] })] : [],
    prs: [],
    todos: [],
    labels: [],
    bots: bot ? [bot] : [],
    keep: null,
  };
}

let root: Root | null = null;
let host: HTMLElement | null = null;
afterEach(() => {
  act(() => root?.unmount());
  host?.remove();
  root = null;
  host = null;
  vi.useRealTimers();
});

function mount(feed: DesktopFeed) {
  // jsdom has none: the card measures itself after each render all the same.
  if (typeof globalThis.ResizeObserver === 'undefined') {
    globalThis.ResizeObserver = class {
      observe() {}
      unobserve() {}
      disconnect() {}
    };
  }
  host = document.body.appendChild(document.createElement('div'));
  root = createRoot(host);
  const render = (f: DesktopFeed, peeked: PeekShown = { key: null, engaged: false }) => act(() => root!.render(<DesktopBot feed={f} lanes={f.lanes} now={NOW} peeked={peeked} onDesktop={new Set()} />));
  render(feed);
  return { render, el: host };
}

const face = (el: HTMLElement) => el.querySelector<HTMLElement>('.ca-deskbot-face')!;
const button = (el: HTMLElement, text: string) => [...el.querySelectorAll('button')].find((b) => b.textContent?.trim() === text)!;

describe('a bot on the desktop', () => {
  it('is its face, with where it stands at its corner: the most urgent of it and its helpers', () => {
    const { render, el } = mount(feedOf(botItem()));
    expect(face(el).querySelector('.ca-emblem')?.textContent).toBe('🛡️');
    expect(face(el).querySelector('.ca-deskbot-badge .ca-glyph--idle')).toBeTruthy();
    // Its session idles while a helper works: it's at work.
    render(feedOf(botItem(), { status: 'working' }));
    expect(face(el).querySelector('.ca-deskbot-badge .ca-glyph--working')).toBeTruthy();
    expect(el.querySelector('.ca-deskbot-bubble')).toBeNull();
    // With no face of its own, a robot on a tile.
    render(feedOf(botItem({ face: undefined })));
    expect(face(el).classList.contains('is-plain')).toBe(true);
  });

  it('pops up what it asks you over its face, answered with a click, your own words going to the peek', async () => {
    const { el } = mount(feedOf(botItem({ asks: [ASK] })));
    const bubble = el.querySelector('.ca-deskbot-bubble')!;
    expect(bubble.textContent).toContain('Rotate the staging key?');
    expect([...bubble.querySelectorAll('.ca-question-choice')].map((c) => c.textContent)).toEqual(['Yes', 'Not yet']);
    // The card never takes the keyboard: no box to type into.
    expect(bubble.querySelector('.ca-question-own')).toBeNull();
    act(() => button(el, 'Write…').click());
    await settle();
    expect(engine.sent('peek_open').map((a) => a.key)).toEqual([S1]);
    act(() => button(el, 'Yes').click());
    act(() => button(el, 'Answer').click());
    await settle();
    expect(engine.sent('bot_op').map((a) => a.op)).toEqual([{ op: 'answer', id: 'b1', ask_id: 'ask-1', at: ASK.at, answers: { 'Rotate the staging key now?': ['Yes'] } }]);
    // Answered, it's gone from over the face, before the engine says so (an empty bubble shows nothing).
    expect(el.querySelector('.ca-deskbot-bubble')?.childElementCount).toBe(0);
  });

  /** The page as laid out, which jsdom doesn't: the face at the card's top, or under the bubble
   *  (`tall`) while the bubble is over it; and the window `screenY` down a 900-point screen. */
  function laidOut(tall: number, screenY: number, availTop: number): () => void {
    const box = (left: number, top: number, width: number, height: number) => ({ left, top, width, height, right: left + width, bottom: top + height, x: left, y: top, toJSON: () => ({}) }) as DOMRect;
    const rects = vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
      const card = this.closest('.ca-deskbot');
      const bubble = !!card?.querySelector('.ca-deskbot-bubble');
      if (this.classList.contains('ca-deskbot-face')) return box(12, bubble && card!.classList.contains('is-up') ? 12 + tall + 12 : 12, FACE, FACE);
      if (this.classList.contains('ca-deskbot')) return box(12, 12, bubble ? 320 : FACE, bubble ? tall + 12 + FACE : FACE);
      return box(0, 0, 0, 0);
    });
    const heights = vi.spyOn(HTMLElement.prototype, 'offsetHeight', 'get').mockImplementation(function (this: HTMLElement) {
      return this.classList.contains('ca-deskbot-bubble') ? tall : 0;
    });
    Object.defineProperty(window, 'screenY', { configurable: true, value: screenY });
    Object.defineProperty(window.screen, 'availTop', { configurable: true, value: availTop });
    Object.defineProperty(window.screen, 'availHeight', { configurable: true, value: 900 });
    return () => {
      rects.mockRestore();
      heights.mockRestore();
      for (const [on, name] of [[window, 'screenY'], [window.screen, 'availTop'], [window.screen, 'availHeight']] as const) delete (on as unknown as Record<string, unknown>)[name];
    };
  }

  it('sizes its window to the bubble only once the bubble is turned the way it goes', () => {
    // The window is at the top of the screen, where new cards go: no room over the face, so the
    // bubble goes under it.
    const restore = laidOut(200, 25, 25);
    try {
      // Every fit keeps the face's middle, 36 down: none is sent for the bubble over it, which
      // would have the window pushed back down onto the screen, and the face kept there.
      const keeps = () => engine.sent('fit_desktop').map((f) => f.keep as number[]);
      const { render, el } = mount(feedOf(botItem()));
      render(feedOf(botItem({ asks: [ASK] })));
      expect(el.querySelector('.ca-deskbot')!.classList.contains('is-down')).toBe(true);
      expect(keeps().length).toBe(2);
      expect(keeps().map((k) => k[1])).toEqual([36, 36]);
      // Asking as it first shows, too.
      act(() => root!.unmount());
      engine.calls.length = 0;
      mount(feedOf(botItem({ asks: [ASK] })));
      expect(keeps().length).toBe(1);
      expect(keeps().map((k) => k[1])).toEqual([36]);
    } finally {
      restore();
    }
  });

  it('put back after a relaunch with its bubble up, turns the bubble the way it was', () => {
    // Its window 300 down the screen, the face under a 400-point bubble, 448 down the window, as
    // the engine kept it. Taken to be at the window's top, the face would have had no room over it.
    const restore = laidOut(400, 300, 0);
    try {
      const { el } = mount({ ...feedOf(botItem({ asks: [ASK] })), keep: [308, 448] });
      expect(el.querySelector('.ca-deskbot')!.classList.contains('is-up')).toBe(true);
      expect(engine.sent('fit_desktop').map((f) => (f.keep as number[])[1])).toEqual([448]);
      act(() => root!.unmount());
      mount(feedOf(botItem({ asks: [ASK] })));
      expect(host!.querySelector('.ca-deskbot')!.classList.contains('is-down')).toBe(true);
    } finally {
      restore();
    }
  });

  it('leaves your own words, written in its conversation, for there: the bubble doesn’t show them, so it doesn’t send them', async () => {
    const q = 'Rotate the staging key now?';
    const draft = botAskDraftKey('b1', 'ask-1');
    writeDraft(draft, writtenAnswers({ call: 'ask-1', picks: {}, own: { [q]: 'After the release' }, at: 0 }));
    try {
      const { render, el } = mount(feedOf(botItem({ asks: [ASK] })));
      expect(el.querySelector('.ca-deskbot-bubble')!.textContent).toContain('Your own words are in its conversation');
      expect(button(el, 'Answer').disabled).toBe(true);
      // A choice of a question that takes one replaces them, as anywhere: what it sends is what shows.
      act(() => button(el, 'Yes').click());
      act(() => button(el, 'Answer').click());
      await settle();
      expect(engine.sent('bot_op').map((a) => (a.op as { answers: unknown }).answers)).toEqual([{ [q]: ['Yes'] }]);
      // One that takes several keeps them beside the picks: still not sent from here.
      const several: BotAsk = { ...ASK, id: 'ask-2', questions: [{ ...ASK.questions[0], multiSelect: true }] };
      const more = botAskDraftKey('b1', 'ask-2');
      writeDraft(more, writtenAnswers({ call: 'ask-2', picks: {}, own: { [q]: 'After the release' }, at: 0 }));
      try {
        render(feedOf(botItem({ asks: [several] })));
        act(() => button(el, 'Yes').click());
        expect(button(el, 'Answer').disabled).toBe(true);
      } finally {
        writeDraft(more, '');
      }
    } finally {
      writeDraft(draft, '');
    }
  });

  it('shows its session in the peek on a click, and with none the bot in Codealong', async () => {
    vi.useFakeTimers();
    const { render, el } = mount(feedOf(botItem()));
    act(() => face(el).click());
    act(() => vi.advanceTimersByTime(CLICK_WAIT_MS));
    vi.useRealTimers();
    await settle();
    // From the face, which its tail points at, ready to type into (peek.rs `from_face`).
    expect(engine.sent('peek_open').map((a) => [a.key, a.face, a.focus])).toEqual([[S1, true, true]]);
    // Its peek up, the face isn't marked: the tail says which it is.
    render(feedOf(botItem()), { key: S1, engaged: true });
    expect(face(el).className).toBe('ca-deskbot-face');
    vi.useFakeTimers();
    render(feedOf(botItem({ session: undefined })));
    act(() => face(el).click());
    act(() => vi.advanceTimersByTime(CLICK_WAIT_MS));
    vi.useRealTimers();
    await settle();
    expect(engine.sent('show_main').map((a) => a.reveal)).toEqual([{ kind: 'bot', id: 'b1' }]);
  });

  it('stays, faded, once the bot is deleted, for you to take off the desktop', () => {
    const { el } = mount(feedOf(null));
    expect(face(el).classList.contains('is-gone')).toBe(true);
    expect(face(el).title).toContain('Security is gone');
  });

  it('hides its ask bubble while snoozed and names the snooze in its tooltip and label', () => {
    const feed = feedOf(botItem({ asks: [ASK] }));
    feed.lanes[0].sessions[0] = { ...feed.lanes[0].sessions[0], status: 'needs', snoozedUntil: NOW + 3_600_000 };
    const { el } = mount(feed);
    expect(el.querySelector('.ca-deskbot-bubble')).toBeNull();
    expect(face(el).getAttribute('aria-label')).toBe('Security, snoozed');
    expect(face(el).title).toContain('Snoozed until');
  });
});

describe('the bubble over a bot’s face', () => {
  const room: Room = { left: 0, top: 25, width: 1500, height: 875 };
  it('goes over the face while there’s room there, else under it', () => {
    expect(bubbleWay({ x: 1400, y: 600 }, 300, room).up).toBe(true);
    // A card in the top right corner, where new cards go: under it.
    expect(bubbleWay({ x: 1400, y: 25 + 12 + FACE / 2 }, 300, room).up).toBe(false);
    // Too tall for either side: the side with more room.
    expect(bubbleWay({ x: 1400, y: 700 }, 900, room).up).toBe(true);
    expect(bubbleWay({ x: 1400, y: 200 }, 900, room).up).toBe(false);
  });

  it('goes out toward the middle of the screen', () => {
    expect(bubbleWay({ x: 1400, y: 600 }, 300, room).left).toBe(true);
    expect(bubbleWay({ x: 100, y: 600 }, 300, room).left).toBe(false);
    // On a second screen to the right of the first.
    expect(bubbleWay({ x: 1600, y: 600 }, 300, { ...room, left: 1500 }).left).toBe(false);
  });
});
