// @vitest-environment jsdom
import { act, engine, settle } from '../testing/dom';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { CLICK_WAIT_MS } from '../bar';
import * as fx from '../testing/fixtures';
import type { BotAsk, BotItem, DesktopFeed, Session } from '../types';
import { bubbleWay, DesktopBot, FACE, type Room } from './DesktopBot';

const NOW = fx.NOW;
const S1 = 'claude:atlas:s1';

function botItem(over: Partial<BotItem> = {}): BotItem {
  return { id: 'b1', slug: 'security', name: 'Security', prompt: 'Keep watch.', folder: '', account: '', freshAfter: '1d', quiet: true, paused: false, may: { send: true, start: true, wake: false }, createdAt: 0, updatedAt: 0, n: 2, waiting: 0, triggers: [], past: [], runs: [], notes: '/n.md', session: S1, face: { emoji: '🛡️', name: 'shield robot' }, ...over };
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
  const render = (f: DesktopFeed) => act(() => root!.render(<DesktopBot feed={f} lanes={f.lanes} now={NOW} peeked={{ key: null, engaged: false }} onDesktop={new Set()} />));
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

  it('keeps its face in place as the window takes its size', () => {
    const { render } = mount(feedOf(botItem()));
    render(feedOf(botItem({ asks: [ASK] })));
    const fits = engine.sent('fit_desktop');
    expect(fits.length).toBeGreaterThan(0);
    expect(fits.every((f) => Array.isArray(f.keep) && (f.keep as number[]).length === 2)).toBe(true);
  });

  it('shows its session in the peek on a click, and with none the bot in Codealong', async () => {
    vi.useFakeTimers();
    const { render, el } = mount(feedOf(botItem()));
    act(() => face(el).click());
    act(() => vi.advanceTimersByTime(CLICK_WAIT_MS));
    vi.useRealTimers();
    await settle();
    expect(engine.sent('peek_open').map((a) => a.key)).toEqual([S1]);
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
