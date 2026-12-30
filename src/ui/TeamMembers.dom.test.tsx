// @vitest-environment jsdom
import { engine, settle } from '../testing/dom';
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
  const of = (over: Partial<TeamView>) => ({
    me: 'me', host: 'me', room: 'r', waiting: false, online: true, pending: [], channels: ['general'], members: [{ id: 'me', name: 'Alex', comment: true }],
    active: [], messages: [], queued: [], unread: [], localKeys: {}, error: null, options: off, ...over,
  }) as unknown as TeamView;
  const change = vi.fn(() => Promise.resolve(null));
  const host = document.body.appendChild(document.createElement('div'));
  const made = createRoot(host);
  root = made;
  /** Shows the team as it reads now. */
  const again = (over: Partial<TeamView>) => act(() => made.render(<TeamMembers project="Northwind" view={of(over)} change={change} busy={false} tab="sharing" />));
  again(over);
  const pane = host.querySelector('#ca-team-options-sharing')!;
  return { pane, change, again, stop: () => [...pane.querySelectorAll('button')].find((b) => b.textContent === 'Stop sharing my work') };
}

describe('what each member shares, in Team settings', () => {
  const session = (id: string) => ({ id, title: 'Retry failed charges', status: 'idle', at: 1, conversation: true });
  const tree = (id: string, ...sessions: string[]) => ({ id, repo: 'northwind/shop', branch: 'main', pr: null, sessions: sessions.map(session) });
  const choices = { activity: true, titles: true, conversations: true, files: false, helpers: true, titlesOnly: false, todos: false };
  const at = (member: string, sessions: ReturnType<typeof tree>[], presence = {}) => ({ member, presence: { looking: null, typing: false, ...presence }, feed: { worktrees: sessions, todos: [] } });
  /** Members, as `says` has Sam's computer: online, or as it last was (`cached`). */
  function members(over: Partial<Record<'active' | 'cached', unknown[]>>) {
    const s = sharing({ members: [{ id: 'me', name: 'Alex', comment: true }, { id: 'sam', name: 'Sam', comment: true }], active: [], ...over } as unknown as Partial<TeamView>);
    const row = [...s.pane.parentElement!.querySelectorAll('#ca-team-options-members .ca-team-row')].find((r) => r.textContent?.includes('Sam'))!;
    return row.querySelector('.ca-team-shares')!;
  }

  it('says how much there is and which choices are on, a session in two worktrees once', () => {
    const says = members({ active: [at('sam', [tree('a', 's1', 's2'), tree('b', 's1')], { shares: choices })] });
    expect(says.querySelector('span')?.textContent).toBe('Shares 2 sessions');
    expect([...says.querySelectorAll('li')].map((l) => l.getAttribute('aria-label'))).toEqual([
      'Titles: shared', 'Conversations: shared', 'Files: not shared', 'Helpers: shared', 'Bots’ work: not shared', 'Todos: not shared',
    ]);
  });

  it('tells sharing with nothing to show now from sharing nothing', () => {
    expect(members({ active: [at('sam', [], { shares: choices })] }).textContent).toContain('Shares sessions, none now');
    expect(members({ active: [at('sam', [], { shares: { ...choices, activity: false } })] }).textContent).toBe('Shares nothing.');
    expect(members({ active: [at('sam', [], { shares: { ...choices, activity: false }, dashboards: [{ id: 'd', hash: 'h' }] })] }).textContent).toBe('Shares 1 dashboard, and no sessions.');
  });

  it('says what it can of a computer that’s away, or whose Codealong doesn’t say', () => {
    expect(members({ cached: [at('sam', [tree('a', 's1')], { shares: choices })] }).querySelector('span')?.textContent).toBe('Shares 1 session when last online');
    expect(members({ cached: [at('sam', [], { shares: choices })] }).querySelector('span')?.textContent).toBe('Shares sessions, none when last online');
    const none = { ...choices, activity: false };
    expect(members({ cached: [at('sam', [], { shares: none })] }).textContent).toBe('Shares nothing when last online.');
    expect(members({ cached: [at('sam', [], { shares: none, dashboards: [{ id: 'd', hash: 'h' }] })] }).textContent).toBe('Shares 1 dashboard when last online, and no sessions.');
    expect(members({}).textContent).toBe('Offline. What they share shows once they’re back.');
    expect(members({ active: [at('sam', [tree('a', 's1')])] }).textContent).toBe('Shares 1 session. Their Codealong needs an update to say what else.');
  });
});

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

  it('follows asking turned on elsewhere, and shares a change made here with it still on', async () => {
    const options = { ...off, activity: true };
    const s = sharing({ options, askingSuggested: ['northwind/web'] });
    const box = (label: string) => [...s.pane.querySelectorAll('label')].find((l) => l.textContent === label)!.querySelector('input')!;
    act(() => box('Session titles and emblems').click());
    s.again({ options: { ...options, agentAsks: true }, askingSuggested: ['northwind/web'] });
    expect([box('Let agents on this Mac ask teammates about a PR').checked, box('Session titles and emblems').checked]).toEqual([true, true]);
    expect(s.pane.textContent).not.toContain('Suggested by');
    const press = async (label: string) => {
      act(() => [...s.pane.querySelectorAll('button')].find((b) => b.textContent === label)!.click());
      await settle();
    };
    engine.answer('team_preview', () => ({ scope: 'approved', feed: { worktrees: [], todos: [] } }));
    await press('Preview sharing');
    await press('Share with this team');
    expect(s.change).toHaveBeenCalledWith({ kind: 'publish', options: { ...options, titles: true, agentAsks: true }, scope: 'approved' });
  });

  it('says which repos suggest letting agents ask teammates, until they may', () => {
    const says = (agentAsks: boolean) => sharing({ options: { ...off, activity: true, agentAsks }, askingSuggested: ['northwind/web'] }).pane.textContent;
    expect(says(false)).toContain('Suggested by the team settings of northwind/web.');
    act(() => root?.unmount());
    expect(says(true)).not.toContain('Suggested by');
  });
});
