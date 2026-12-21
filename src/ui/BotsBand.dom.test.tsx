// @vitest-environment jsdom
import { engine, settle } from '../testing/dom';
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it } from 'vitest';
import { closeBotDialog, useBotDialog } from '../botDialog';
import type { BotsShown } from '../bots';
import { lane, session } from '../testing/fixtures';
import type { Session } from '../types';
import { BotsBand, botStands } from './BotsBand';
import type { SessionItem } from './SessionsView';

const NOW = 1_800_000_000_000;
let cleanup: (() => void) | null = null;

afterEach(() => {
  cleanup?.();
  cleanup = null;
  closeBotDialog();
});

const l = lane({ id: '/r', path: '/r', sessions: [] });
const bot = (key: string, over: Partial<Session> = {}): SessionItem => ({
  kind: 'agent',
  key: `/r::${key}`,
  lane: l,
  session: session({ key, title: key, status: 'idle', statusSince: NOW - 60_000, lastActivity: NOW - 60_000, bot: { id: key, slug: key, name: `Bot ${key}`, n: 3, current: true }, ...over }),
});

interface Seen {
  selected: string[];
  menus: string[];
  shown: BotsShown[];
  toggles: number;
}

function mount(bots: SessionItem[], over: { under?: (k: string) => SessionItem[] | undefined; folded?: boolean; empty?: boolean; selectedKey?: string | null; shown?: BotsShown; searching?: boolean } = {}) {
  const seen: Seen = { selected: [], menus: [], shown: [], toggles: 0 };
  const host = document.createElement('div');
  document.body.append(host);
  const root = createRoot(host);
  let dialog: ReturnType<typeof useBotDialog> = null;
  function Watch() {
    dialog = useBotDialog();
    return null;
  }
  act(() =>
    root.render(
      <>
        <Watch />
        <BotsBand
          bots={bots}
          under={over.under ?? (() => undefined)}
          shown={over.shown ?? 'active'}
          onShown={(next) => seen.shown.push(next)}
          folded={!!over.folded}
          // A search withholds the caret's toggle (sectionFolds.ts `toggleFor`).
          onToggle={over.searching ? undefined : () => void seen.toggles++}
          empty={!!over.empty}
          selectedKey={over.selectedKey ?? null}
          now={NOW}
          onSelect={(r) => seen.selected.push(r.key)}
          onContextMenu={(r) => seen.menus.push(r.key)}
        />
      </>,
    ),
  );
  cleanup = () => {
    act(() => root.unmount());
    host.remove();
  };
  return { host, seen, dialog: () => dialog };
}

const faces = (host: HTMLElement) => [...host.querySelectorAll<HTMLButtonElement>('.ca-botsband-face')];

describe('the bots’ band', () => {
  it('shows each bot’s face in order, what it stands at, and rings the one the panel shows', () => {
    const asking = bot('asking', { waitingHelpers: { working: 0, waiting: 1, since: NOW } });
    const { host } = mount([bot('quiet'), bot('busy', { status: 'working' }), asking], { selectedKey: asking.key });
    expect(faces(host).map((f) => f.getAttribute('aria-label'))).toEqual(['Bot quiet, idle', 'Bot busy, working', 'Bot asking, needs you']);
    expect(faces(host).map((f) => f.className)).toEqual(['ca-botsband-face', 'ca-botsband-face', 'ca-botsband-face is-needs is-selected']);
  });

  it('shows a recording light and names the listening bot even with its rows folded', () => {
    const notes = bot('notes', { listening: true });
    const { host } = mount([notes], { folded: true });
    const [face] = faces(host);
    expect(face.getAttribute('aria-label')).toBe('Bot notes, listening');
    expect(face.querySelector('.ca-botsband-badge .ca-glyph--listening')).toBeTruthy();
    expect(botStands(notes.session, 'listening', NOW)).toBe('Listening · session 3');
  });

  it('opens a bot from its face, has its menu on a right-click, and makes one from the +', () => {
    const one = bot('one');
    const { host, seen, dialog } = mount([one]);
    act(() => faces(host)[0].click());
    act(() => void faces(host)[0].dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true })));
    expect(seen.selected).toEqual([one.key]);
    expect(seen.menus).toEqual([one.key]);
    act(() => host.querySelector<HTMLButtonElement>('.ca-botsband-new')!.click());
    expect(dialog()).toBe('new');
  });

  it('pins a bot to the desktop as its face is dragged out of the window, and the drag doesn’t open it', async () => {
    const one = bot('one');
    const { host, seen } = mount([one]);
    const face = faces(host)[0];
    act(() => void face.dispatchEvent(new MouseEvent('pointerdown', { bubbles: true, button: 0, clientX: 10, clientY: 10 })));
    act(() => void window.dispatchEvent(new MouseEvent('pointermove', { clientX: 60, clientY: 10 })));
    await settle();
    // The engine follows the pointer from here, and pins the bot once it leaves the window.
    expect(engine.sent('drag_to_desktop')).toEqual([{ pin: { ref: 'bot', key: 'one' } }]);
    act(() => void window.dispatchEvent(new MouseEvent('pointerup', { clientX: 60, clientY: 10 })));
    act(() => face.click());
    expect(seen.selected).toEqual([]);
    // The click a drag ends in is let through again after it.
    await settle();
  });

  it('shows the idle bots from a link, as Pinned shows its snoozed pins, and folds the rows away from its caret', () => {
    const link = (h: HTMLElement) => h.querySelector<HTMLButtonElement>('.ca-botsband-idle');
    const { host, seen } = mount([bot('one'), bot('two', { status: 'working' })]);
    expect([link(host)?.textContent, link(host)?.getAttribute('aria-expanded')]).toEqual(['Show 1 idle', 'false']);
    expect(link(host)?.title).toBe('1 idle bot, out of sight until it needs you, it’s your turn, it listens or it works:\nBot one');
    expect(host.querySelector('.ca-botsband-filter')).toBeNull();
    act(() => link(host)!.click());
    expect(seen.shown).toEqual(['all']);
    act(() => host.querySelector<HTMLButtonElement>('.ca-botsband-fold')!.click());
    expect(seen.toggles).toBe(1);
    cleanup?.();
    const all = mount([bot('one')], { shown: 'all' });
    expect([link(all.host)?.textContent, link(all.host)?.getAttribute('aria-expanded')]).toEqual(['Hide idle', 'true']);
    act(() => link(all.host)!.click());
    expect(all.seen.shown).toEqual(['active']);
    cleanup?.();
    // None with no idle bot, nor while the rows are folded away.
    expect(link(mount([bot('two', { status: 'working' })]).host)).toBeNull();
    cleanup?.();
    expect(link(mount([bot('one')], { folded: true }).host)).toBeNull();
  });

  it('only counts the idle bots while a search lists every one, as Pinned does its snoozed pins', () => {
    const { host, seen } = mount([bot('one'), bot('two', { status: 'working' })], { searching: true });
    const said = host.querySelector<HTMLElement>('.ca-botsband-idle')!;
    expect([said.tagName, said.textContent, said.title]).toEqual(['SPAN', '1 idle', '1 idle bot, listed while you search:\nBot one']);
    act(() => said.click());
    expect(seen.shown).toEqual([]);
  });

  it('closes as a folded heading does when nothing is listed under it', () => {
    const open = mount([bot('one')]);
    expect(open.host.querySelector('.ca-botsband')!.classList.contains('is-folded')).toBe(false);
    cleanup?.();
    const empty = mount([bot('one')], { empty: true });
    expect(empty.host.querySelector('.ca-botsband')!.classList.contains('is-folded')).toBe(true);
  });

  it('says on its card where a bot stands, since when, and on which session', () => {
    const s = bot('one', { status: 'working', statusSince: NOW - 12 * 60_000 }).session;
    expect(botStands(s, 'working', NOW)).toBe('Working for 12m · session 3');
    expect(botStands({ ...s, lastActivity: NOW - 3 * 3600_000 }, 'idle', NOW)).toBe('Idle · last active 3h ago · session 3');
    expect(botStands({ ...s, bot: { ...s.bot!, current: false } }, 'stopped', NOW)).toBe('No session');
  });
});
