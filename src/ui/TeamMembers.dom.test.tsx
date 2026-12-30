// @vitest-environment jsdom
import { act } from '../testing/dom';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, describe, expect, it } from 'vitest';
import type { TeamView } from '../types';
import { TeamMembers } from './TeamMembers';

let root: Root | null = null;
afterEach(() => {
  act(() => root?.unmount());
  root = null;
});

const off = { activity: false, titles: false, titlesOnly: false, conversations: false, files: false, helpers: false, todos: false, agentLinks: false, agentAsks: false };

/** Team settings, over a team that's `over`. */
function settings(over: Partial<TeamView>) {
  const view = {
    me: 'me', host: 'me', room: 'r', waiting: false, online: true, pending: [], channels: ['general'], members: [{ id: 'me', name: 'Alex', comment: true }],
    active: [], messages: [], queued: [], unread: [], localKeys: {}, error: null, options: off, ...over,
  } as unknown as TeamView;
  const host = document.body.appendChild(document.createElement('div'));
  const made = createRoot(host);
  root = made;
  act(() => made.render(<TeamMembers project="Northwind" view={view} change={() => Promise.resolve(null)} busy={false} />));
  return host;
}

describe('what each member shares, in Team settings', () => {
  const session = (id: string) => ({ id, title: 'Retry failed charges', status: 'idle', at: 1, conversation: true });
  const tree = (id: string, ...sessions: string[]) => ({ id, repo: 'northwind/shop', branch: 'main', pr: null, sessions: sessions.map(session) });
  const choices = { activity: true, titles: true, conversations: true, files: false, helpers: true, titlesOnly: true, bots: 'titles', protected: 'off', todos: false };
  const at = (member: string, sessions: ReturnType<typeof tree>[], presence = {}) => ({ member, presence: { looking: null, typing: false, ...presence }, feed: { worktrees: sessions, todos: [] } });
  /** Members, as `says` has Sam's computer: online, or as it last was (`cached`). */
  function members(over: Partial<Record<'active' | 'cached', unknown[]>>) {
    const s = settings({ members: [{ id: 'me', name: 'Alex', comment: true }, { id: 'sam', name: 'Sam', comment: true }], active: [], ...over } as unknown as Partial<TeamView>);
    const row = [...s.querySelectorAll('#ca-team-options-members .ca-team-row')].find((r) => r.textContent?.includes('Sam'))!;
    return row.querySelector('.ca-team-shares')!;
  }

  it('says how much there is and which choices are on, a session in two worktrees once', () => {
    const says = members({ active: [at('sam', [tree('a', 's1', 's2'), tree('b', 's1')], { shares: choices })] });
    expect(says.querySelector('span')?.textContent).toBe('Shares 2 sessions');
    expect([...says.querySelectorAll('li')].map((l) => l.getAttribute('aria-label'))).toEqual([
      'Session titles and emblems: shared', 'Conversations: shared', 'Pictures and files: not shared', 'Helpers: shared', 'Todos: not shared', 'Bots: by title only', 'Protected accounts: not shared',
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
    expect(members({}).textContent).toBe('What they share shows once they’re back.');
    expect(members({ active: [at('sam', [tree('a', 's1')])] }).textContent).toBe('Shares 1 session. Their Codealong needs an update to say what else.');
  });
});
