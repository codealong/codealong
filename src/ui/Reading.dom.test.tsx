// @vitest-environment jsdom
import { afterEach, describe, expect, it } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import { createElement } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { Reading } from './Tip';
import type { ServerWait } from '../types';

// A board's loading screen while the app's start waits on Codealong's server (Tip.tsx `Reading`,
// serverWait.ts): it says the server is switching builds, rather than only that it reads
// sessions, whether the wait began before the window listened or after.

const answered = settle;
let root: Root | null = null;
afterEach(() => {
  if (root) act(() => root?.unmount());
  root = null;
  document.body.innerHTML = '';
});

function mount(server: boolean): HTMLElement {
  const host = document.createElement('div');
  document.body.append(host);
  const made = (root = createRoot(host));
  act(() => made.render(createElement(Reading, { what: 'Reading sessions…', place: 'board', server })));
  return host;
}

const switching = (since: number): ServerWait => ({ kind: 'switching', since, canStop: true, load: { level: 'strained', perCpu: 30, cpus: 10, memoryFree: 5, memoryShort: true } });

describe('the loading screen while the start waits on the server', () => {
  it('says the server is switching builds when the wait began before the window listened', async () => {
    engine.answer('server_wait', switching(Date.now() - 125_000));
    const host = mount(true);
    await answered();
    expect(host.querySelector('.ca-reading-what')?.textContent).toBe('Switching Codealong’s server to this build…');
    expect(host.querySelector('.ca-reading-detail')?.textContent).toMatch(/^Your agents and terminals carry on through it\. 2:0\d so far; it usually takes seconds\. This machine is short on memory, which slows it down\.$/);
    expect(host.querySelector('.ca-tip')).toBeNull();
  });

  it('hears a wait as it begins, and reads sessions again once the board is in', async () => {
    const host = mount(true);
    await answered();
    expect(host.querySelector('.ca-reading-what')?.textContent).toBe('Reading sessions…');
    act(() => engine.emit('server-wait', switching(Date.now())));
    expect(host.querySelector('.ca-reading-what')?.textContent).toBe('Switching Codealong’s server to this build…');
    expect(host.querySelector('.ca-reading-detail')?.textContent).toBe('Your agents and terminals carry on through it.');
    act(() => engine.emit('server-wait', null));
    expect(host.querySelector('.ca-reading-what')?.textContent).toBe('Reading sessions…');
  });

  it('asks nothing of the server where the reading isn’t the server’s board', async () => {
    engine.answer('server_wait', switching(Date.now()));
    const host = mount(false);
    await answered();
    expect(engine.sent('server_wait')).toEqual([]);
    expect(host.querySelector('.ca-reading-what')?.textContent).toBe('Reading sessions…');
  });

  it('offers Start fresh once a switch has gone on a minute, asking first, as it ends agents', async () => {
    engine.answer('server_wait', switching(Date.now() - 30_000));
    const host = mount(true);
    await answered();
    const button = (label: string) => [...host.querySelectorAll('button')].find((b) => b.textContent === label);
    expect(button('Start fresh…')).toBeUndefined();
    act(() => engine.emit('server-wait', switching(Date.now() - 90_000)));
    act(() => button('Start fresh…')?.click());
    expect(host.textContent).toContain('with the agents and terminals it’s carrying over');
    act(() => button('Keep waiting')?.click());
    expect(button('End them and start fresh')).toBeUndefined();
    act(() => button('Start fresh…')?.click());
    act(() => button('End them and start fresh')?.click());
    await answered();
    expect(engine.sent('start_server_fresh')).toEqual([{}]);
    expect(button('Start fresh…')).toBeUndefined();
  });

  it('offers no Start fresh for a switch it can’t end', async () => {
    engine.answer('server_wait', { ...switching(Date.now() - 300_000), canStop: false });
    const host = mount(true);
    await answered();
    expect([...host.querySelectorAll('button')].map((b) => b.textContent)).toEqual([]);
  });

  it('takes no read asked before a push that came since, which would put back the wait it ended', async () => {
    let settleRead: (w: ServerWait | null) => void = () => {};
    engine.answer('server_wait', () => new Promise((resolve) => (settleRead = resolve)));
    const host = mount(true);
    await answered();
    // The board is in while the read is out: the wait is over.
    act(() => engine.emit('server-wait', null));
    settleRead(switching(Date.now() - 90_000));
    await answered();
    expect(host.querySelector('.ca-reading-what')?.textContent).toBe('Reading sessions…');
  });
});
