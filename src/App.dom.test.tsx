// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { act, engine, settle } from './testing/dom';
import { createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { App } from './App';
import { board as makeBoard, devicesView, lane as makeLane, session as makeSession } from './testing/fixtures';
import type { ShortcutKeys } from './types';
import type { AppCommands, CommandName, ServerCommands } from './wire/commands';

type Commands = ServerCommands & AppCommands;
type Reply<K extends CommandName> = Commands[K]['result'] | ((args: Record<string, unknown>) => Commands[K]['result']);

// jsdom does not ship matchMedia or ResizeObserver.
if (!window.matchMedia) {
  window.matchMedia = ((query: string) => ({
    matches: false,
    media: query,
    onchange: null,
    addListener: () => {},
    removeListener: () => {},
    addEventListener: () => {},
    removeEventListener: () => {},
    dispatchEvent: () => false,
  })) as typeof window.matchMedia;
}
if (!globalThis.ResizeObserver) {
  globalThis.ResizeObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
}
if (!Element.prototype.scrollIntoView) {
  Element.prototype.scrollIntoView = () => {};
}

describe('App root smoke', () => {
  it('mounts against the stand-in engine and renders sessions from the board', async () => {
    const now = Date.now();
    const session = makeSession({
      key: 'claude:claude:smoke-1',
      id: 'smoke-1',
      title: 'Verify root shell mount',
      status: 'unread',
      live: true,
      lastActivity: now - 10_000,
      statusSince: now - 10_000,
    });
    const lane = makeLane({ id: '/r/smoke', path: '/r/smoke', project: 'Acme', repo: 'smoke', callsign: 'smoke', sessions: [session] });
    const board = makeBoard({
      generatedAt: now,
      rev: 1,
      loading: false,
      lanes: [lane],
      projects: [{ name: 'Acme', lanes: 1, repos: [{ name: 'smoke', lanes: 1, folder: false }] }],
    });

    const stubbed: CommandName[] = [];
    const stub = <K extends CommandName>(cmd: K, reply: Reply<K>) => {
      stubbed.push(cmd);
      engine.answer(cmd, reply);
    };
    const emptyPage = { items: [], before: null, after: 0 };
    stub('get_board', board);
    stub('devices', devicesView());
    stub('setup_needed', false);
    stub('boards_list', []);
    stub('desktop_pins', []);
    stub('bar_mode', { mode: 'floating', notch: null, keepOpen: false });
    stub('terminal_windows', []);
    stub('update_status', { current: '0.38.0', state: 'idle' });
    stub('quick_shortcut', (args) => ({ which: (args.which as ShortcutKeys | undefined) ?? 'quick', shortcut: '', error: null }));
    stub('session_windows', []);
    stub('take_opened_link', null);
    stub('side_get', null);
    stub('session_page', emptyPage);
    stub('session_newer', emptyPage);
    stub('session_way', { kind: 'typed', app: 'Terminal' });
    stub('session_stream', null);

    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    const container = document.createElement('div');
    document.body.appendChild(container);
    const root = createRoot(container);

    try {
      await act(async () => {
        root.render(createElement(App));
      });
      await settle();
      await settle();
      expect(container.textContent).toContain('Verify root shell mount');
      expect(engine.unanswered).toEqual([]);
      const called = new Set(engine.calls.map((c) => c.cmd));
      expect(stubbed.filter((cmd) => !called.has(cmd))).toEqual([]);
      expect(errorSpy).not.toHaveBeenCalled();
    } finally {
      await act(async () => root.unmount());
      container.remove();
      errorSpy.mockRestore();
    }
  });
});
