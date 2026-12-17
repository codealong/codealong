// @vitest-environment jsdom
// A session on another of your Macs has its terminals there (remote_terminals.rs): the window reads
// them from that Mac while a place shows the session, opens and closes them there, and has them in
// the session's menu, as it does this Mac's.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { engine, mountHook, settle } from './testing/dom';
import * as fx from './testing/fixtures';
import { closeTerminal, ownTerminalFor, THEIRS_EVERY, theirTerminalsOf, useSessionTerminals } from './terminals';
import type { DeviceView, TerminalGlance } from './types';

const MINI = 'a1b2c3d4e5';

/** A session on the Mini, a key of its own for each test, since what's read is kept by key. */
let n = 0;
const sessionOnMini = () => `@${MINI}:claude:claude:s${++n}`;
const tab = (key: string, id: string, over: Partial<TerminalGlance> = {}): TerminalGlance => ({ id: `@${MINI}:${id}`, session: key, title: '', shell: 'zsh', folder: '~/northwind', startedAt: 1, running: true, ...over });
const mini = (over: Partial<DeviceView> = {}): DeviceView => fx.deviceView({ short: MINI, online: true, remoteControl: true, terminals: true, ...over });

afterEach(() => {
  vi.useRealTimers();
});

describe('another Mac’s session’s terminals', () => {
  it('are read from it while a place shows the session, and again every few seconds', async () => {
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    const key = sessionOnMini();
    let listed = [tab(key, 't-1')];
    engine.answer('session_terminals', () => listed);
    const shown = mountHook(() => useSessionTerminals(key, undefined, mini()));
    await settle();
    expect(engine.sent('session_terminals')).toEqual([{ key }]);
    expect(shown.current?.map((t) => t.id)).toEqual([`@${MINI}:t-1`]);

    // One opened there shows here at the next read; a second place showing it reads nothing more.
    listed = [tab(key, 't-1'), tab(key, 't-2', { program: 'vim' })];
    const card = mountHook(() => useSessionTerminals(key, undefined, mini()));
    vi.advanceTimersByTime(THEIRS_EVERY);
    await settle();
    expect(engine.sent('session_terminals')).toHaveLength(2);
    expect(card.current?.map((t) => t.id)).toEqual([`@${MINI}:t-1`, `@${MINI}:t-2`]);

    // Once nothing shows it, it isn't read again.
    shown.unmount();
    card.unmount();
    vi.advanceTimersByTime(THEIRS_EVERY * 3);
    await settle();
    expect(engine.sent('session_terminals')).toHaveLength(2);
  });

  it('aren’t asked for of a Mac that doesn’t show them here, isn’t there or takes no control from here, and this Mac’s are the board’s', async () => {
    const key = sessionOnMini();
    const older = mountHook(() => useSessionTerminals(key, undefined, mini({ terminals: false })));
    const away = mountHook(() => useSessionTerminals(key, undefined, mini({ online: false })));
    // It would send their screens, but refuse the size and keys a drawer here sends.
    const watchOnly = mountHook(() => useSessionTerminals(key, undefined, mini({ remoteControl: false })));
    await settle();
    expect(older.current).toBeUndefined();
    expect(away.current).toBeUndefined();
    expect(watchOnly.current).toBeUndefined();
    expect(ownTerminalFor(key, '/r/app', undefined, undefined, () => {}, mini({ remoteControl: false }))).toBeUndefined();
    expect(engine.sent('session_terminals')).toEqual([]);
    const here = [tab('claude:claude:h', 't-5')];
    expect(mountHook(() => useSessionTerminals('claude:claude:h', here, null)).current).toBe(here);
    expect(ownTerminalFor(key, '/r/app', undefined, undefined, () => {}, mini({ terminals: false }))).toBeUndefined();
  });

  it('open from its menu on that Mac, and come and go in its drawer at once', async () => {
    const key = sessionOnMini();
    engine.answer('session_terminals', () => []);
    const shown = mountHook(() => useSessionTerminals(key, undefined, mini()));
    await settle();
    expect(shown.current).toEqual([]);

    // New terminal (⌃`) opens one there, whatever this Mac keeps its own in.
    engine.answer('terminal_open', () => tab(key, 't-7'));
    const own = ownTerminalFor(key, '/r/app', 'terminal', undefined, () => {}, mini());
    expect(own?.has).toBe(false);
    own?.run();
    await settle();
    expect(engine.sent('terminal_open')).toEqual([expect.objectContaining({ key, command: null })]);
    expect(shown.current?.map((t) => t.id)).toEqual([`@${MINI}:t-7`]);
    expect(ownTerminalFor(key, '/r/app', 'terminal', undefined, () => {}, mini())?.has).toBe(true);

    await closeTerminal(theirTerminalsOf(key)[0]);
    await settle();
    expect(engine.sent('terminal_close')).toEqual([{ id: `@${MINI}:t-7` }]);
    expect(shown.current).toEqual([]);
  });
});
