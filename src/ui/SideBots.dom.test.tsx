// @vitest-environment jsdom
import { engine, settle } from '../testing/dom';
import { act, type ReactNode } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it } from 'vitest';
import { closeBotDialog, openBotDialog, useBotDialog } from '../botDialog';
import type { BotsShown } from '../bots';
import { NEW_BOT_DROP, setBotDropOver } from '../botDialog';
import { bot as botItem, lane, session } from '../testing/fixtures';
import type { Session } from '../types';
import { BotsHeading } from './BotRows';
import { botStands, SideBots } from './SideBots';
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

function render(node: ReactNode) {
  const host = document.createElement('div');
  document.body.append(host);
  const root = createRoot(host);
  act(() => root.render(node));
  cleanup = () => {
    act(() => root.unmount());
    host.remove();
  };
  return host;
}

/** The sidebar's bots, open or on its rail, and what's asked of the window. */
function side(rows: SessionItem[], over: { under?: Map<string, SessionItem[]>; selectedKey?: string | null; rail?: boolean } = {}) {
  const seen = { selected: [] as string[], menus: [] as string[], placed: [] as [string, number][] };
  let on: ReturnType<typeof useBotDialog> = null;
  function Watch() {
    on = useBotDialog();
    return null;
  }
  const host = render(
    <>
      <Watch />
      <SideBots rows={rows} under={over.under ?? new Map()} selectedKey={over.selectedKey ?? null} project="All projects" bots={[]} now={NOW} rail={over.rail} onSelect={(r) => seen.selected.push(r.key)} onMenu={(r) => seen.menus.push(r.key)} onPlace={(k, i) => seen.placed.push([k, i])} />
    </>,
  );
  return { host, seen, open: () => on };
}

const rows = (host: HTMLElement) => [...host.querySelectorAll<HTMLButtonElement>('.ca-sidebot')];

describe('the bots in the sidebar', () => {
  it('lists every bot in order with where it stands, its helpers counted, and no mark on an idle one', () => {
    const helper = bot('helper', { bot: null, status: 'needs' });
    const { host } = side([bot('quiet'), bot('busy', { status: 'working' }), bot('asking')], { under: new Map([['asking', [helper]]]) });
    expect(rows(host).map((r) => r.getAttribute('aria-label'))).toEqual(['Bot quiet, idle', 'Bot busy, working', 'Bot asking, needs you']);
    expect(rows(host).map((r) => r.querySelectorAll('.ca-sidebot-badge').length)).toEqual([0, 1, 1]);
    expect(rows(host).map((r) => r.classList.contains('is-waiting'))).toEqual([false, false, true]);
    expect(rows(host).map((r) => r.textContent)).toEqual(['Bot quiet', 'Bot busy', 'Bot asking']);
  });

  it('marks a paused bot, and leaves its place to what it’s at while it’s at something', () => {
    const paused = (key: string, over: Partial<Session> = {}) => bot(key, { bot: { id: key, slug: key, name: `Bot ${key}`, n: 3, current: true, paused: true }, ...over });
    const { host } = side([paused('still'), paused('busy', { status: 'working' })]);
    expect(rows(host).map((r) => r.getAttribute('aria-label'))).toEqual(['Bot still, paused, idle', 'Bot busy, paused, working']);
    expect(rows(host).map((r) => [...r.querySelectorAll('.ca-sidebot-badge')].map((b) => !!b.querySelector('.ca-glyph')))).toEqual([[false], [true]]);
    expect(botStands(paused('still').session, 'idle', NOW)).toBe('Paused · Idle · last active 1m ago · session 3');
  });

  it('shows no grip, though a bot can be dragged among the others', () => {
    const { host } = side([bot('one'), bot('two')]);
    expect(host.querySelector('.ca-grip')).toBeNull();
    expect(rows(host).every((r) => r.dataset.dragOf)).toBe(true);
  });

  it('marks one that lives on another machine on its face, its name left whole', () => {
    const away = bot('away');
    away.lane = lane({ id: '@mini:/r', device: { short: 'mini', name: 'Sam’s Mac mini', color: 'blue', online: true, lastSeen: null } });
    const { host } = side([away, bot('here')]);
    expect(rows(host).map((r) => r.textContent)).toEqual(['Bot away', 'Bot here']);
    expect(rows(host).map((r) => r.getAttribute('aria-label'))).toEqual(['Bot away, on Mac mini, idle', 'Bot here, idle']);
    expect(rows(host).map((r) => r.querySelectorAll('.ca-sidebot-face > .ca-sidebot-device').length)).toEqual([1, 0]);
  });

  it('shows their faces alone on the rail, each named to a reader', () => {
    const { host } = side([bot('notes', { listening: true })], { rail: true });
    const [face] = rows(host);
    expect([face.getAttribute('aria-label'), face.textContent]).toEqual(['Bot notes, listening', '']);
    expect(face.querySelector('.ca-sidebot-badge .ca-glyph--listening')).toBeTruthy();
    expect(host.querySelector('.ca-side-label')).toBeNull();
  });

  it('shows a bot on a click, has its menu on a right-click, and makes one from New bot, there with none', () => {
    const one = bot('one');
    const { host, seen } = side([one]);
    act(() => rows(host)[0].click());
    act(() => void rows(host)[0].dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true })));
    expect([seen.selected, seen.menus]).toEqual([[one.key], [one.key]]);
    cleanup?.();
    const none = side([]);
    act(() => none.host.querySelector<HTMLButtonElement>('button[aria-label="New bot"]')!.click());
    expect(none.open()).toBe('new');
  });

  it('lights the bot the panel shows, or the one whose settings show in its place', () => {
    const [one, two] = [bot('one'), bot('two')];
    const { host } = side([one, two], { selectedKey: one.key });
    const lit = () => rows(host).map((r) => r.getAttribute('aria-pressed'));
    expect(lit()).toEqual(['true', 'false']);
    act(() => openBotDialog(botItem({ id: 'two' })));
    expect(lit()).toEqual(['false', 'true']);
    act(() => closeBotDialog());
    act(() => openBotDialog('new'));
    expect(lit()).toEqual(['false', 'false']);
    expect(host.querySelector('.ca-side-newbot')!.classList.contains('is-active')).toBe(true);
  });

  it('shows the bot a session held over it would go under', () => {
    const { host } = side([bot('one'), bot('two')]);
    act(() => setBotDropOver('two'));
    expect(rows(host).map((r) => r.classList.contains('is-drop'))).toEqual([false, true]);
    // Over New bot or the heading, it would be made one.
    act(() => setBotDropOver(NEW_BOT_DROP));
    expect(rows(host).some((r) => r.classList.contains('is-drop'))).toBe(false);
    expect([...host.querySelectorAll('[data-new-bot-drop]')].map((r) => r.classList.contains('is-drop'))).toEqual([true, true]);
    act(() => setBotDropOver(null));
  });

  it('pins a bot to the desktop as it’s dragged out of the window, and the drag doesn’t open it', async () => {
    const one = bot('one');
    const { host, seen } = side([one]);
    const face = rows(host)[0];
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

  it('says on its card where a bot stands, since when, and on which session', () => {
    const s = bot('one', { status: 'working', statusSince: NOW - 12 * 60_000 }).session;
    expect(botStands(s, 'working', NOW)).toBe('Working for 12m · session 3');
    expect(botStands({ ...s, lastActivity: NOW - 3 * 3600_000 }, 'idle', NOW)).toBe('Idle · last active 3h ago · session 3');
    expect(botStands({ ...s, bot: { ...s.bot!, current: false } }, 'stopped', NOW)).toBe('No session');
    const snoozed = { ...s, snoozedUntil: NOW + 3600_000 };
    expect(botStands(snoozed, 'idle', NOW)).toMatch(/^Snoozed until .+ · session 3$/);
    expect(botStands(snoozed, 'working', NOW)).toMatch(/^Working for 12m · snoozed until .+ · session 3$/);
    const { host } = side([bot('asleep', { status: 'needs', snoozedUntil: NOW + 3600_000 })]);
    expect(rows(host)[0].getAttribute('aria-label')).toBe('Bot asleep, snoozed');
  });
});

interface Seen {
  shown: BotsShown[];
  toggles: number;
}

/** The heading over the bots' rows in Sessions. */
function heading(bots: SessionItem[], over: { folded?: boolean; selectedKey?: string | null; shown?: BotsShown; searching?: boolean } = {}) {
  const seen: Seen = { shown: [], toggles: 0 };
  const host = render(
    <BotsHeading
      bots={bots}
      count={1}
      under={() => undefined}
      shown={over.shown ?? 'active'}
      onShown={(next) => seen.shown.push(next)}
      folded={!!over.folded}
      // A search withholds the caret's toggle (sectionFolds.ts `toggleFor`).
      onToggle={over.searching ? undefined : () => void seen.toggles++}
      selectedKey={over.selectedKey ?? null}
      drop={false}
    />,
  );
  return { host, seen };
}

describe('the heading over the bots in Sessions', () => {
  const link = (h: HTMLElement) => h.querySelector<HTMLElement>('.ca-bots-idle');

  it('shows the idle bots from a link, as Pinned shows its snoozed pins, and folds the rows away from its caret', () => {
    const { host, seen } = heading([bot('one'), bot('two', { status: 'working' })]);
    expect(host.querySelector('.ca-bay-toggle')!.textContent).toBe('Bots1');
    expect([link(host)?.textContent, link(host)?.getAttribute('aria-expanded')]).toEqual(['Show 1 idle', 'false']);
    expect(link(host)?.title).toBe('1 idle bot, out of sight until it needs you, it’s your turn, it listens or it works:\nBot one');
    act(() => link(host)!.click());
    expect(seen.shown).toEqual(['all']);
    act(() => host.querySelector<HTMLButtonElement>('.ca-bay-toggle')!.click());
    expect(seen.toggles).toBe(1);
    cleanup?.();
    const all = heading([bot('one')], { shown: 'all' });
    expect([link(all.host)?.textContent, link(all.host)?.getAttribute('aria-expanded')]).toEqual(['Hide idle', 'true']);
    act(() => link(all.host)!.click());
    expect(all.seen.shown).toEqual(['active']);
  });

  it('has no link with no idle bot out of sight, nor while the rows are folded away', () => {
    expect(link(heading([bot('two', { status: 'working' })]).host)).toBeNull();
    cleanup?.();
    expect(link(heading([bot('one')], { folded: true }).host)).toBeNull();
    cleanup?.();
    // The one the panel shows is listed, idle or not.
    const one = bot('one');
    expect(link(heading([one], { selectedKey: one.key }).host)).toBeNull();
  });

  it('only counts the idle bots while a search lists every one', () => {
    const { host, seen } = heading([bot('one'), bot('two', { status: 'working' })], { searching: true });
    const said = link(host)!;
    expect([said.tagName, said.textContent, said.title]).toEqual(['SPAN', '1 idle', '1 idle bot, listed while you search:\nBot one']);
    act(() => said.click());
    expect(seen.shown).toEqual([]);
  });

  it('says snoozed when snoozed bots are out of sight, alone or beside idle ones', () => {
    const asleep = bot('asleep', { status: 'needs', snoozedUntil: NOW + 3600_000 });
    const { host } = heading([asleep, bot('busy', { status: 'working' })]);
    expect(link(host)?.textContent).toBe('Show 1 snoozed');
    expect(link(host)?.title).toMatch(/^1 snoozed bot, out of sight until it’s back:\nBot asleep, until /);
    cleanup?.();
    const shown = heading([asleep], { shown: 'all' });
    expect(link(shown.host)?.textContent).toBe('Hide snoozed');
    cleanup?.();
    const mixed = heading([bot('plain'), asleep]);
    expect(link(mixed.host)?.textContent).toBe('Show 1 idle, 1 snoozed');
    expect(link(mixed.host)?.title).toMatch(/^1 idle and 1 snoozed bots, .+\nBot plain\nBot asleep, until /);
  });
});
