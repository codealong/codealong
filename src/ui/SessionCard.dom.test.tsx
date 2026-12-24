// @vitest-environment jsdom
import { act, engine, settle } from '../testing/dom';
import { createRoot } from 'react-dom/client';
import { expect, it } from 'vitest';
import * as fx from '../testing/fixtures';
import type { BotItem } from '../types';
import { SessionCard, type WindowCan } from './SessionCard';

globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver;

it('heads a bot’s session as the main window does: its status under its name, and its dashboards', async () => {
  const session = fx.session({ key: 'claude:claude:sec', title: 'Security', bot: { id: 'b-sec', slug: 'security', name: 'Security', n: 2, current: true } });
  const lane = fx.lane({ id: '/r/app', project: 'Northwind', sessions: [session] });
  const bot: BotItem = { id: 'b-sec', slug: 'security', name: 'Security', prompt: '', folder: '', account: '', freshAfter: '1d', quiet: true, paused: false, may: { send: true, start: true, wake: false }, createdAt: 0, updatedAt: 0, n: 2, waiting: 0, triggers: [], past: [], runs: [], notes: '', status: { line: '2 at work', at: fx.NOW, session: session.key }, dashboards: [{ id: 'd-1', name: 'Obligations', project: 'Northwind' }] };
  engine.answer('session_page', () => ({ items: [], before: null, after: 0, key: session.key }));
  engine.answer('session_pending', () => null);
  engine.answer('session_stream', () => null);
  engine.answer('session_way', () => ({ kind: 'typed', app: 'Ghostty' }));
  engine.answer('side_get', () => null);
  engine.answer('side_past', () => []);
  engine.answer('desktop_pins', () => []);
  engine.answer('show_main', () => null);
  const can: WindowCan = { report: { error: () => {}, info: () => {} }, open: () => {} };
  const el = document.body.appendChild(document.createElement('div'));
  const root = createRoot(el);
  act(() => root.render(<SessionCard lane={lane} session={session} apps={fx.board().apps} now={fx.NOW} board={fx.board({ lanes: [lane], bots: [bot] })} can={can} canFor={() => can} onShowSession={() => {}} onShowLane={() => {}} onShowTodo={() => {}} />));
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
