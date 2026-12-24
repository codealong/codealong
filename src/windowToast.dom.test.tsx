// @vitest-environment jsdom
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { act, engine, mountHook, settle } from './testing/dom';
import { useCardHost } from './ui/cardHost';
import { useToasts } from './ui/Toasts';
import { SidebarUpdate } from './ui/Updates';
import { useMainWindowChrome } from './useMainWindowChrome';

// What one window asks another to say as a toast (api/windows.ts `windowToast`) keeps whether it's
// that something went wrong, from where it's said to the toast that shows it.

/** What was asked of other windows since the test began. */
const asked = () => engine.calls.filter((c) => c.cmd === 'plugin:event|emit_to' && c.args.event === 'toast').map((c) => [(c.args.target as { label: string }).label, c.args.payload]);

beforeEach(() => {
  engine.answer('bar_mode', { mode: 'floating' });
  engine.answer('desktop_pins', []);
});

describe('what a window is asked to say', () => {
  it('shows as news or as something wrong, as it was asked', async () => {
    const w = mountHook(() => {
      const toasts = useToasts();
      useMainWindowChrome(null, toasts);
      return toasts;
    });
    await settle();
    act(() => engine.emitTo('main', 'toast', { text: 'Copied the session ID.', wrong: false }));
    expect(w.current.toast).toEqual({ text: 'Copied the session ID.', wrong: false });
    act(() => engine.emitTo('main', 'toast', { text: 'Ghostty said no.', wrong: true }));
    expect(w.current.toast).toEqual({ text: 'Ghostty said no.', wrong: true });
  });
});

describe('a peek opened beside the main window', () => {
  it('asks it to say which it is', async () => {
    const live = { board: null, needBoard: () => Promise.reject(new Error('none')), there: null } as unknown as Parameters<typeof useCardHost>[0]['live'];
    const { report } = mountHook(() => useCardHost({ sessionKey: 'claude:a:one', beside: 'main', live, apps: undefined, terminal: 'ghostty', away: () => {} })).current;
    report.info('Copied the session ID.');
    report.error('There’s no room on the desktop.');
    await settle();
    expect(asked()).toEqual([
      ['main', { text: 'Copied the session ID.', wrong: false }],
      ['main', { text: 'There’s no room on the desktop.', wrong: true }],
    ]);
  });
});

describe('Switch, to a build kept aside', () => {
  let root: Root;
  beforeEach(() => {
    root = createRoot(document.body.appendChild(document.createElement('div')));
    engine.answer('update_status', { current: '0.5.0', state: 'off', held: { bundle: '/t/held/Codealong Dev.app', commit: '9f8e7d6c', clean: true, script: '/r/scripts/relaunch.sh', heldAt: 9 } });
  });
  afterEach(() => act(() => root.unmount()));
  const press = async () => {
    act(() => root.render(<SidebarUpdate />));
    await settle();
    act(() => document.querySelector<HTMLButtonElement>('.ca-side-update')?.click());
    await settle();
  };

  it('says what’s coming as news', async () => {
    await press();
    expect(asked()).toEqual([['main', { text: 'Switching: Codealong quits and opens the new build in a moment.', wrong: false }]]);
  });

  it('says why it couldn’t as something wrong', async () => {
    engine.answer('switch_build', () => {
      throw new Error('The build is gone.');
    });
    await press();
    expect(asked()).toEqual([['main', { text: 'The build is gone.', wrong: true }]]);
  });
});
