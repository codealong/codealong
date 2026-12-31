// @vitest-environment jsdom
import { act, engine, press, settle } from '../testing/dom';
import type { ReactNode } from 'react';
import { createRoot } from 'react-dom/client';
import { beforeEach, expect, it, vi } from 'vitest';
import * as fx from '../testing/fixtures';
import type { BotItem } from '../types';
import { botLink, sessionLink } from '../codealongLinks';
import { BotConversation } from './BotConversation';
import { useCardHost, useLiveSession, type LiveSession } from './cardHost';
import { SessionCard, type WindowCan } from './SessionCard';

globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver;

const BOT: BotItem = { id: 'b-sec', slug: 'security', name: 'Security', prompt: '', folder: '', account: '', freshAfter: '1d', paused: false, may: { send: true, start: true, wake: false }, createdAt: 0, updatedAt: 0, n: 2, waiting: 0, triggers: [], past: [], runs: [], notes: '' };
const can: WindowCan = { report: { error: () => {}, info: () => {} }, open: () => {} };
const around = { apps: fx.board().apps, now: fx.NOW, can, canFor: () => can, onShowSession: () => {}, onShowLane: () => {}, onShowTodo: () => {} };

beforeEach(() => {
  engine.answer('session_page', () => ({ items: [], before: null, after: 0, key: '' }));
  engine.answer('session_pending', () => null);
  engine.answer('session_stream', () => null);
  engine.answer('session_way', () => ({ kind: 'typed', app: 'Ghostty' }));
  engine.answer('side_get', () => null);
  engine.answer('side_past', () => []);
  engine.answer('desktop_pins', () => []);
  engine.answer('show_main', () => null);
});

it('heads a bot’s session as the main window does: its status under its name, and its dashboards', async () => {
  const session = fx.session({ key: 'claude:claude:sec', title: 'Security', bot: { id: 'b-sec', slug: 'security', name: 'Security', n: 2, current: true } });
  const lane = fx.lane({ id: '/r/app', project: 'Northwind', sessions: [session] });
  const bot: BotItem = { ...BOT, status: { line: '2 at work', at: fx.NOW, session: session.key }, dashboards: [{ id: 'd-1', name: 'Obligations', project: 'Northwind' }] };
  const el = document.body.appendChild(document.createElement('div'));
  const root = createRoot(el);
  act(() => root.render(<SessionCard {...around} lane={lane} session={session} board={fx.board({ lanes: [lane], bots: [bot] })} />));
  await settle();

  expect(el.querySelector('.ca-sessinsp-who > .ca-sessinsp-title + .ca-botconv-status')?.textContent).toBe('2 at work');
  const chip = el.querySelector<HTMLButtonElement>('.ca-sessinsp-links > .ca-keptchip')!;
  expect(chip.textContent).toBe('Obligations dashboard');
  act(() => chip.click());
  expect(engine.sent('show_main').map((a) => a.reveal)).toEqual([{ kind: 'dashboard', id: 'd-1', project: 'Northwind' }]);
  // Its settings are the main window's, so its face opens nothing here.
  expect(el.querySelector('.ca-botmark')?.tagName).toBe('SPAN');

  act(() => root.unmount());
  el.remove();
});

/** A bot on the Mac mini and its session there; this Mac has a bot of the same name, which isn't the
 *  one shown, and a session of its own. */
const PATROL = { id: '@mini:b-sec', slug: 'patrol', name: 'Patrol', n: 2, current: true };
const there = fx.session({ key: '@mini:claude:claude:sec', id: 'sec', title: 'Patrol', status: 'idle', bot: PATROL });
const thereLane = fx.lane({ id: '@mini:/r/app', project: 'Northwind', device: { short: 'mini', name: 'Mac mini', color: 'teal', online: true, lastSeen: null }, sessions: [there] });
const here = fx.session({ key: 'codex:work:here', id: 'here', title: 'Patch the parser' });
const told = { lane: thereLane, session: there };
const linked = (over: Partial<BotItem> = {}): BotItem => ({ ...BOT, id: PATROL.id, slug: PATROL.slug, name: PATROL.name, session: there.key, ...over });
const question = { question: 'Which release goes first?', header: 'Release', options: [{ label: 'The patch' }, { label: 'The minor' }], multiSelect: false };

function linkedMac(bot: BotItem) {
  engine.answer('get_board', () => fx.board({ lanes: [fx.lane({ id: '/r/parser', sessions: [here] })], bots: [{ ...BOT, slug: 'patrol', status: { line: 'All quiet', at: fx.NOW, session: '' } }] }));
  engine.answer('devices', () => fx.devicesView({ devices: [fx.deviceView({ short: 'mini', name: 'Mac mini', online: true, remoteControl: true, delegation: true })], lanes: [thereLane], bots: [bot] }));
}
/** What a window that shows the bot's session draws (`children`), its links finding what it lists. */
function Host({ children }: { children: (live: LiveSession) => ReactNode }) {
  const live = useLiveSession(told, true);
  useCardHost({ sessionKey: there.key, live, apps: undefined, terminal: 'Terminal', away: () => {} });
  return children(live);
}
const card = (live: LiveSession) => <SessionCard {...around} lane={live.lane!} session={live.session!} board={live.board} device={live.device} there={live.there} />;

async function mount(children: (live: LiveSession) => ReactNode) {
  const el = document.body.appendChild(document.createElement('div'));
  const root = createRoot(el);
  act(() => root.render(<Host>{children}</Host>));
  await settle();
  return { el, off: () => (act(() => root.unmount()), el.remove()) };
}

it('has what a bot on another of your Macs is at, and its question to answer', async () => {
  linkedMac(linked({ status: { line: 'Two to go', at: fx.NOW, session: there.key }, asks: [{ id: 'ask-1', at: fx.NOW, title: 'Which release', questions: [question] }] }));
  engine.answer('bot_op', () => null);
  const { el, off } = await mount(card);

  expect(el.querySelector('.ca-sessinsp-who > .ca-botconv-status')?.textContent).toBe('Two to go');
  const tray = el.querySelector('.ca-botask-tray')!;
  expect(tray.textContent).toContain('Which release goes first?');
  act(() => tray.querySelector<HTMLButtonElement>('.ca-question-choice')!.click());
  await settle();
  act(() => [...tray.querySelectorAll('button')].find((b) => /Answer/.test(b.textContent ?? ''))!.click());
  await settle();
  // To the bot by its id there, which the engine sends on to its Mac.
  expect(engine.sent('bot_op').map((a) => a.op)).toEqual([expect.objectContaining({ op: 'answer', id: PATROL.id })]);
  off();
});

it('finds what a bot on another of your Macs names on the Mac it means', async () => {
  const hrefs = (el: Element | null) => [...(el?.querySelectorAll('a') ?? [])].map((a) => a.getAttribute('href'));
  // In its words, a bot of its Mac's, not this Mac's of the same name; in what it's about, whole
  // session keys as the engine wrote them for this Mac, and a short id and a name as it did.
  const words = 'As codealong://bot/patrol said.';
  const about = [here.key, there.key, 'codealong://session/sec', 'bot:patrol'];
  const its = sessionLink(there.key);
  const named = [sessionLink(here.key), its, its, its];

  const bot = linked({ asks: [{ id: 'ask-1', at: fx.NOW, title: 'Which release', text: words, about, questions: [question], session: there.key }] });
  linkedMac(bot);
  const shown = await mount(card);
  expect(hrefs(shown.el.querySelector('.ca-botask-context'))).toEqual([its]);
  act(() => shown.el.querySelector<HTMLButtonElement>('.ca-botask-more-about')!.click());
  expect(hrefs(shown.el.querySelector('.ca-botask-tray .ca-botconv-about'))).toEqual(named);
  shown.off();

  // And in its conversation, where what it said before it moved from this Mac names what's here.
  const reply = (at: number, session: string) => ({ kind: 'reply', at, text: words, about, session });
  engine.answer('bot_conversation', () => ({ entries: [reply(fx.NOW - 2, 'claude:claude:before'), reply(fx.NOW - 1, there.key)], start: 0, total: 2 }));
  const talk = await mount(() => <BotConversation bot={bot} session={null} now={fx.NOW} onShowSession={() => {}} />);
  const [before, since] = talk.el.querySelectorAll('.ca-botconv-said');
  expect(hrefs(since.querySelector('.ca-thread-agent'))).toEqual([its]);
  expect(hrefs(since.querySelector('.ca-botconv-about'))).toEqual(named);
  expect(hrefs(before.querySelector('.ca-thread-agent'))).toEqual([botLink('patrol')]);
  talk.off();
});

it('says a worktree reused on another of your Macs stays as its session is marked done, wherever that’s listed', async () => {
  const own = '/r/app/.codealong/worktrees/brave-otter';
  const says = async (reuse: 'free' | null) => {
    linkedMac(linked());
    const at = { ...thereLane, sessions: [{ ...there, live: false, ownWorktree: own }] };
    engine.answer('devices', () => fx.devicesView({ devices: [fx.deviceView({ short: 'mini', online: true })], lanes: [at, { ...thereLane, id: `@mini:${own}`, path: own, reuse, sessions: [] }] }));
    // With its head, as the notch shows it.
    const { el, off } = await mount((live) => <SessionCard {...around} lane={live.lane!} session={live.session!} board={live.board} device={live.device} there={live.there} hotkeys={{}} />);
    const title = [...el.querySelectorAll('button')].find((b) => b.title.startsWith('Mark as done:'))?.title;
    off();
    return title;
  };
  expect(await says('free')).toContain('Its worktree (brave-otter) stays: you reuse it for new work');
  expect(await says(null)).toContain('its worktree (brave-otter) goes too unless something there would be lost');
});

it('advances a queue card on ⇧⌘E when the session is already archived, and says so in Done’s tooltip', async () => {
  const archived = fx.session({ key: 'claude:northwind:old', title: 'Old chat', archived: true, live: false, pid: null });
  const lane = fx.lane({ id: '/r/app', project: 'Northwind', sessions: [archived] });
  const left = vi.fn();
  const el = document.body.appendChild(document.createElement('div'));
  const root = createRoot(el);
  const queue = { next: { title: 'Next chat' }, left: 1, ready: 0, onNext: () => {}, waiting: false };
  const renderCard = (over: Partial<Parameters<typeof SessionCard>[0]> = {}) => {
    act(() =>
      root.render(
        <SessionCard
          {...around}
          can={{ ...can, left }}
          lane={lane}
          session={archived}
          board={fx.board({ lanes: [lane] })}
          hotkeys={{}}
          queue={queue}
          {...over}
        />,
      ),
    );
  };

  renderCard();
  await settle();
  const doneBtn = () => [...el.querySelectorAll('button')].find((b) => b.textContent?.startsWith('Done')) as HTMLButtonElement | undefined;
  expect(doneBtn()?.disabled).toBe(true);
  expect(doneBtn()?.title).toBe('It’s archived already: ⇧⌘E goes on to the next');

  // ⇧⌘E advances without asking the engine to archive again.
  expect(press('Shift+Cmd+E').defaultPrevented).toBe(true);
  expect(left).toHaveBeenCalledTimes(1);
  expect(left).toHaveBeenCalledWith('archived already');
  expect(engine.sent('session_done')).toEqual([]);

  // While the card is already transitioning out, the key is consumed without double-advancing.
  renderCard({ outgoing: true });
  expect(press('Shift+Cmd+E').defaultPrevented).toBe(true);
  expect(left).toHaveBeenCalledTimes(1);

  // Outside a queue (or when only another view has items), Done's tooltip doesn't promise a jump.
  renderCard({ queue: { ...queue, elsewhere: '1 PR waiting' } });
  expect(doneBtn()?.title).toBe('It’s archived already (⇧⌘E)');

  // A teammate's archived session has no Done button and is never acted on.
  renderCard({ lane: { ...lane, teammate: { name: 'Maya', person: 'maya', room: 'r1', owner: 'o1', offline: false } } });
  expect(doneBtn()).toBeUndefined();
  expect(press('Shift+Cmd+E').defaultPrevented).toBe(false);
  expect(left).toHaveBeenCalledTimes(1);

  act(() => root.unmount());
  el.remove();
});
