// @vitest-environment jsdom
import { afterEach, describe, expect, it } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import { createElement } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { drawNoticesHere, reportedNotices } from '../notices';
import { BUSY_FRESH_NOTICE, BUSY_NOTICE, STOP_AFTER_MS } from '../serverWait';
import { useBusyNotice } from './useServerWait';
import type { ServerWait } from '../types';

// A window that already shows a board when its connection to Codealong's server goes quiet keeps
// the board, out of date, and has no loading screen to say why (view.rs `follow`, serve.rs
// `wait_out_busy`): the wait on a server too busy to answer comes to it as a notice instead, with
// Start fresh once it has gone on a minute, and goes once the server's board is in.

let root: Root | null = null;
let stop: (() => void) | null = null;
afterEach(() => {
  if (root) act(() => root?.unmount());
  root = null;
  stop?.();
  stop = null;
});

function Probe({ on, now }: { on: boolean; now: number }) {
  useBusyNotice(on, now);
  return null;
}

/** Mounts the hook in a window that draws its notices; what to render it with again. */
function mount(on: boolean, now: number): (now: number) => void {
  stop = drawNoticesHere();
  const host = document.createElement('div');
  document.body.append(host);
  const made = (root = createRoot(host));
  act(() => made.render(createElement(Probe, { on, now })));
  return (later) => act(() => made.render(createElement(Probe, { on, now: later })));
}

const busy = (since: number): ServerWait => ({ kind: 'busy', since, canStop: true });
const keys = () => reportedNotices().map((n) => n.key);

describe('a server too busy to answer, in a window that shows a board', () => {
  it('is said in a notice, with Start fresh once it has gone on a minute, until the board is in', async () => {
    const began = Date.now();
    const again = mount(true, began);
    await settle();
    expect(keys()).toEqual([]);
    act(() => engine.emit('server-wait', busy(began)));
    expect(keys()).toEqual([BUSY_NOTICE]);
    again(began + STOP_AFTER_MS);
    expect(keys()).toEqual([BUSY_FRESH_NOTICE]);
    // The server answered and its board is in (view.rs `say_wait(None)`).
    act(() => engine.emit('server-wait', null));
    expect(keys()).toEqual([]);
  });

  it('is taken back as the window goes, and not said where a loading screen says it', async () => {
    const began = Date.now();
    mount(true, began);
    await settle();
    act(() => engine.emit('server-wait', busy(began)));
    expect(keys()).toEqual([BUSY_NOTICE]);
    act(() => root?.unmount());
    root = null;
    expect(keys()).toEqual([]);
    stop?.();
    mount(false, began);
    await settle();
    act(() => engine.emit('server-wait', busy(began)));
    expect(keys()).toEqual([]);
  });
});
