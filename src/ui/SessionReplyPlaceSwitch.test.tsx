// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import { createElement } from 'react';
import { createRoot } from 'react-dom/client';
import * as fx from '../testing/fixtures';
import type { Session, StartAccount } from '../types';
import { Reply } from './SessionReply';

globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

const claudeAccount: StartAccount = {
  name: 'claude',
  harness: 'claude',
  chosen: 'codealong',
  unavailable: null,
  defaultModel: 'opus',
  models: [{ id: 'opus', label: 'Opus' }],
  efforts: [{ id: 'high', label: 'High' }],
  places: [
    { place: 'codealong', label: 'Codealong', behind: false },
    { place: 'terminal', label: 'Ghostty', behind: false },
    { place: 'background', label: 'Background', behind: false },
    { place: 'claude-app', label: 'Claude app', behind: false },
  ],
  resumes: ['codealong', 'terminal', 'background', 'claude-app'],
  switchesModel: true,
  switchesEffort: true,
  switchesMidTurn: true,
  switchesInApp: false,
};

function renderReply(session: Session, way: unknown = null) {
  engine.answer('start_options', () => ({ accounts: [claudeAccount], codexProjects: [], claudeModels: [] }));
  engine.answer('session_way', () => way);
  engine.answer('session_pending', () => null);
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  act(() => {
    root.render(createElement(Reply, { session, terminal: 'Ghostty', onOpen: vi.fn() }));
  });
  return {
    host,
    unmount: () => {
      act(() => root.unmount());
      host.remove();
    },
  };
}

describe('Reply place switcher dropdown (both directions)', () => {
  it('opens the Codealong dropdown on a hosted Asks-you session and moves it to Ghostty when picked', async () => {
    const moved: Array<{ key: string; place: string }> = [];
    engine.answer('switch_session_place', (args: unknown) => {
      moved.push(args as { key: string; place: string });
      return { message: 'Resumed “CMMC LVL 1” in Ghostty.', opened: false };
    });
    const s = fx.session({
      key: 'claude:claude:cmmc',
      title: 'CMMC LVL 1',
      harness: 'claude',
      account: 'claude',
      status: 'needs',
      asks: true,
      live: true,
      hosted: true,
      model: 'opus',
      effort: 'xhigh',
    });
    const { host, unmount } = renderReply(s, null);
    await settle();
    await settle();
    await settle();

    const chip = host.querySelector<HTMLButtonElement>('.ca-composer-who .ca-modemenu-chip');
    expect(chip).not.toBeNull();
    expect(chip?.textContent).toContain('Codealong');
    expect(chip?.title).toContain('Switch where it runs');

    act(() => chip!.click());
    await settle();

    const opts = Array.from(host.querySelectorAll<HTMLButtonElement>('.ca-composer-who .ca-picker-opt'));
    expect(opts.map((b) => b.textContent)).toEqual(expect.arrayContaining([expect.stringContaining('Codealong'), expect.stringContaining('Ghostty')]));
    expect(opts.every((b) => !b.disabled)).toBe(true);

    const ghostty = opts.find((b) => b.textContent?.includes('Ghostty'));
    act(() => ghostty!.click());
    await settle();

    expect(moved).toEqual([{ key: s.key, place: 'terminal' }]);
    expect(host.querySelector('.ca-composer-note')?.textContent).toContain('Resumed “CMMC LVL 1” in Ghostty.');
    unmount();
  });

  it('opens the Ghostty dropdown on a live terminal session and moves it into Codealong when picked', async () => {
    const moved: Array<{ key: string; place: string }> = [];
    engine.answer('switch_session_place', (args: unknown) => {
      moved.push(args as { key: string; place: string });
      return { message: 'Codealong runs “Fix bug” now: its panel here takes the next prompt.', opened: false };
    });
    const s = fx.session({
      key: 'claude:claude:term1',
      title: 'Fix bug',
      harness: 'claude',
      account: 'claude',
      status: 'idle',
      live: true,
      hosted: false,
      surface: 'cli',
      pid: 4242,
    });
    const { host, unmount } = renderReply(s, { kind: 'typed', app: 'Ghostty' });
    await settle();
    await settle();
    await settle();

    const chip = host.querySelector<HTMLButtonElement>('.ca-composer-who .ca-modemenu-chip');
    expect(chip).not.toBeNull();
    expect(chip?.textContent).toContain('Ghostty');

    act(() => chip!.click());
    await settle();

    const opts = Array.from(host.querySelectorAll<HTMLButtonElement>('.ca-composer-who .ca-picker-opt'));
    const codealong = opts.find((b) => b.textContent?.includes('Codealong'));
    expect(codealong?.disabled).toBe(false);

    act(() => codealong!.click());
    await settle();

    expect(moved).toEqual([{ key: s.key, place: 'codealong' }]);
    expect(host.querySelector('.ca-composer-note')?.textContent).toContain('Codealong runs “Fix bug” now');
    unmount();
  });

  it('disables other places while a hosted session is mid-turn', async () => {
    const s = fx.session({
      key: 'claude:claude:busy1',
      title: 'Busy',
      harness: 'claude',
      account: 'claude',
      status: 'working',
      live: true,
      hosted: true,
    });
    const { host, unmount } = renderReply(s, null);
    await settle();
    await settle();
    await settle();

    const chip = host.querySelector<HTMLButtonElement>('.ca-composer-who .ca-modemenu-chip');
    expect(chip?.title).toContain('once its turn ends');

    act(() => chip!.click());
    await settle();

    const opts = Array.from(host.querySelectorAll<HTMLButtonElement>('.ca-composer-who .ca-picker-opt'));
    const ghostty = opts.find((b) => b.textContent?.includes('Ghostty'));
    const codealong = opts.find((b) => b.textContent?.includes('Codealong'));
    expect(ghostty?.disabled).toBe(true);
    expect(ghostty?.textContent).toContain('Once its turn ends');
    expect(codealong?.disabled).toBe(false);
    unmount();
  });
});
