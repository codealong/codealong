// @vitest-environment jsdom
import { act, engine, settle } from '../testing/dom';
import { createRoot } from 'react-dom/client';
import { beforeEach, expect, it } from 'vitest';
import * as fx from '../testing/fixtures';
import type { BotItem, Lane, Session } from '../types';
import { useLiveSession } from './cardHost';
import { SessionCard, type WindowCan } from './SessionCard';

globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver;

const BOT: BotItem = { id: 'b-sec', slug: 'security', name: 'Security', prompt: '', folder: '', account: '', freshAfter: '1d', quiet: true, paused: false, may: { send: true, start: true, wake: false }, createdAt: 0, updatedAt: 0, n: 2, waiting: 0, triggers: [], past: [], runs: [], notes: '' };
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

it('has what a bot on another of your Macs is at, and its question to answer', async () => {
  const session = fx.session({ key: '@mini:claude:claude:sec', title: 'Patrol', status: 'idle', bot: { id: '@mini:b-sec', slug: 'patrol', name: 'Patrol', n: 2, current: true } });
  const lane = fx.lane({ id: '@mini:/r/app', project: 'Northwind', device: { short: 'mini', name: 'Mac mini', color: 'teal', online: true, lastSeen: null }, sessions: [session] });
  const bot: BotItem = { ...BOT, id: '@mini:b-sec', slug: 'patrol', name: 'Patrol', session: session.key, status: { line: 'Two to go', at: fx.NOW, session: session.key }, asks: [{ id: 'ask-1', at: fx.NOW, title: 'Which release', text: 'Which release goes first?', questions: [{ question: 'Which release goes first?', header: 'Release', options: [{ label: 'The patch' }, { label: 'The minor' }], multiSelect: false }] }] };
  // This Mac has a bot of the same name, which isn't the one shown.
  engine.answer('get_board', () => fx.board({ bots: [{ ...BOT, id: 'b-sec', status: { line: 'All quiet', at: fx.NOW, session: '' } }] }));
  engine.answer('devices', () => fx.devicesView({ devices: [fx.deviceView({ short: 'mini', name: 'Mac mini', online: true, remoteControl: true, delegation: true })], lanes: [lane], bots: [bot] }));
  engine.answer('bot_op', () => null);
  function Card({ told }: { told: { lane: Lane; session: Session } }) {
    const live = useLiveSession(told, true);
    return <SessionCard {...around} lane={live.lane!} session={live.session!} board={live.board} device={live.device} there={live.there} />;
  }
  const told = { lane, session };
  const el = document.body.appendChild(document.createElement('div'));
  const root = createRoot(el);
  act(() => root.render(<Card told={told} />));
  await settle();

  expect(el.querySelector('.ca-sessinsp-who > .ca-botconv-status')?.textContent).toBe('Two to go');
  const tray = el.querySelector('.ca-botask-tray')!;
  expect(tray.textContent).toContain('Which release goes first?');
  act(() => tray.querySelector<HTMLButtonElement>('.ca-question-choice')!.click());
  await settle();
  act(() => [...tray.querySelectorAll('button')].find((b) => /Answer/.test(b.textContent ?? ''))!.click());
  await settle();
  // To the bot by its id there, which the engine sends on to its Mac.
  expect(engine.sent('bot_op').map((a) => (a.op as { op: string; id: string }))).toEqual([expect.objectContaining({ op: 'answer', id: '@mini:b-sec' })]);

  act(() => root.unmount());
  el.remove();
});
