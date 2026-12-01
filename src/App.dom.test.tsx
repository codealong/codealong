// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { act, engine, settle } from './testing/dom';
import { createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { App } from './App';
import { board as makeBoard, devicesView, lane as makeLane, session as makeSession } from './testing/fixtures';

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

    engine.answer('get_board', board);
    engine.answer('get_devices', devicesView());
    engine.answer('setup_needed', false);
    engine.answer('get_editor_icons', {});
    engine.answer('saved_views_load', []);
    engine.answer('boards_list', []);
    engine.answer('desktop_pins', []);
    engine.answer('bar_mode', { mode: 'floating' });
    engine.answer('session_page', { items: [], before: null, after: 0, key: session.key });
    engine.answer('session_way_in', { mode: 'terminal', label: 'Terminal' });
    engine.answer('session_stream', null);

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
      expect(errorSpy).not.toHaveBeenCalled();
    } finally {
      await act(async () => root.unmount());
      container.remove();
      errorSpy.mockRestore();
    }
  });
});
