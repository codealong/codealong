// @vitest-environment jsdom
import { settle } from '../testing/dom';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { TeamView } from '../types';
import { TeamMembers } from './TeamMembers';

let root: Root | null = null;
afterEach(() => {
  act(() => root?.unmount());
  root = null;
});

const off = { activity: false, titles: false, conversations: false, files: false, helpers: false, todos: false, agentLinks: false, agentAsks: false };

/** Team settings › Sharing, over a team this computer shares `over` with. */
function sharing(over: Partial<TeamView>) {
  const view = {
    me: 'me', host: 'me', room: 'r', waiting: false, online: true, pending: [], channels: ['general'], members: [{ id: 'me', name: 'Alex', comment: true }],
    active: [], messages: [], queued: [], unread: [], localKeys: {}, error: null, options: off, ...over,
  } as unknown as TeamView;
  const change = vi.fn(() => Promise.resolve(null));
  const host = document.body.appendChild(document.createElement('div'));
  const made = createRoot(host);
  root = made;
  act(() => made.render(<TeamMembers project="Northwind" view={view} change={change} busy={false} tab="sharing" />));
  const pane = host.querySelector('#ca-team-options-sharing')!;
  return { pane, change, stop: () => [...pane.querySelectorAll('button')].find((b) => b.textContent === 'Stop sharing my work') };
}

describe('what this computer shares, in Team settings', () => {
  it('counts dashboards, and stops them, though nothing else is shared', async () => {
    const s = sharing({ dashboards: 2 });
    expect(s.pane.querySelector('h2')?.textContent).toBe('Share from this Mac · On');
    expect(s.pane.textContent).toContain('2 dashboards shared, each from its own menu');
    act(() => s.stop()?.click());
    await settle();
    expect(s.change).toHaveBeenCalledWith({ kind: 'publish', options: off, scope: '' });
  });

  it('is off, with nothing to stop, when nothing is shared', () => {
    const s = sharing({ dashboards: 0 });
    expect(s.pane.querySelector('h2')?.textContent).toBe('Share from this Mac · Off');
    expect(s.pane.textContent).not.toContain('from its own menu');
    expect(s.stop()).toBeUndefined();
  });
});
