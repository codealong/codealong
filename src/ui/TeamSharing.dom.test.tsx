// @vitest-environment jsdom
import { act, engine, settle } from '../testing/dom';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { NOTHING } from '../teamSharing';
import type { ProjectFeed, PublishOptions, TeamChange, TeamView } from '../types';
import { TeamSharing } from './TeamSharing';

let root: Root | null = null;
afterEach(() => {
  act(() => root?.unmount());
  root = null;
});

const on: PublishOptions = { ...NOTHING, activity: true, titles: true };
const feed = (repo: string, ...sessions: string[]): ProjectFeed => ({ todos: [], worktrees: [{ id: repo, repo, branch: 'main', pr: null, sessions: sessions.map((id) => ({ id, title: id, status: 'idle', at: 1, conversation: true })) }] });

/** Sharing, over a team that has `options` from this computer. The engine takes what's published,
 *  unless `refuse` says it doesn't. */
async function sharing(over: Partial<TeamView>, refuse: () => boolean = () => false) {
  let view = {
    me: 'me', host: 'me', room: 'r', members: [{ id: 'me', name: 'Alex', comment: true }, { id: 'sam', name: 'Sam', comment: true }],
    active: [{ member: 'me', presence: { looking: null, typing: false }, feed: feed('northwind/shop', 'one') }], options: NOTHING, ...over,
  } as unknown as TeamView;
  const host = document.body.appendChild(document.createElement('div'));
  const made = createRoot(host);
  root = made;
  const change = vi.fn((c: TeamChange) => {
    if (refuse()) return Promise.resolve(false as const);
    if (c.kind === 'publish') view = { ...view, options: c.options, dashboards: undefined };
    draw();
    return Promise.resolve(null);
  });
  const draw = () => made.render(<TeamSharing project="Northwind" view={view} change={change} busy={false} shown />);
  act(draw);
  await settle();
  const box = (word: string) => [...host.querySelectorAll('label')].find((l) => l.textContent?.startsWith(word))!.querySelector('input')!;
  const amount = (word: string) => [...host.querySelectorAll('.is-amount')].find((r) => r.querySelector('span')!.textContent === word)?.querySelector('[role=radiogroup]');
  const button = (word: string) => [...host.querySelectorAll('button')].find((b) => b.textContent === word);
  return {
    host, change, button, box,
    /** The level picked for bots or protected accounts, and those that can't be. */
    level: (word: string) => {
      const seg = amount(word);
      return seg && { on: seg.querySelector('[aria-checked=true]')!.textContent!, off: [...seg.querySelectorAll('button')].filter((b) => b.disabled).map((b) => b.textContent!) };
    },
    pick: async (word: string, level: string) => { act(() => [...amount(word)!.querySelectorAll('button')].find((b) => b.textContent === level)!.click()); await settle(); },
    /** The team as it reads now, changed from somewhere else. */
    reads: async (now: Partial<TeamView>) => { view = { ...view, ...now }; act(draw); await settle(); },
    says: () => host.querySelector('[role=status]')?.textContent,
    press: async (word: string) => { act(() => button(word)!.click()); await settle(); },
    tick: async (word: string) => { act(() => box(word).click()); await settle(); },
  };
}

describe('what this computer shares, in Team settings', () => {
  it('shows what a tick would let out, and changes nothing until it’s approved', async () => {
    engine.answer('team_preview', ({ options }: { options: PublishOptions }) => ({ scope: 'seen', feed: options.helpers ? feed('northwind/shop', 'one', 'two') : feed('northwind/shop', 'one') }));
    const s = await sharing({ options: on });
    expect(s.says()).toBe('Sharing with 1 teammate');
    expect(s.button('Update sharing')).toBeUndefined();
    await s.tick('Helpers');
    expect(s.says()).toBe('Adds helpers.');
    expect([...s.host.querySelectorAll('.ca-share-row')].map((r) => r.textContent)).toEqual(['onemain', 'twoNewmain']);
    expect(s.change).not.toHaveBeenCalled();
    await s.press('Update sharing');
    expect(s.change).toHaveBeenCalledWith({ kind: 'publish', options: { ...on, helpers: true }, scope: 'seen' });
    expect(s.says()).toBe('Sharing with 1 teammate');
  });

  it('can’t be approved while what’s listed is for the choices before', async () => {
    let answer = () => {};
    engine.answer('team_preview', ({ options }: { options: PublishOptions }) => (options.todos ? new Promise((done) => { answer = () => done({ scope: 'new', feed: feed('northwind/shop') }); }) : { scope: 'old', feed: feed('northwind/shop') }));
    const s = await sharing({ options: on });
    await s.tick('Todos');
    expect(s.button('Update sharing')?.disabled).toBe(true);
    answer();
    await settle();
    expect(s.button('Update sharing')?.disabled).toBe(false);
  });

  it('keeps the choices and reads the list again when the engine turns them down', async () => {
    let scope = 'first';
    engine.answer('team_preview', () => ({ scope, feed: feed('northwind/shop') }));
    let refused = false;
    const s = await sharing({ options: on }, () => !refused && (refused = true));
    await s.tick('Todos');
    scope = 'second';
    await s.press('Update sharing');
    expect(s.says()).toBe('Adds todos.');
    await s.press('Update sharing');
    expect(s.change.mock.calls.map(([c]) => c.kind === 'publish' && c.scope)).toEqual(['first', 'second']);
  });

  it('offers a repository the project took in since, with nothing else changed', async () => {
    engine.answer('team_preview', () => ({ scope: 'both', feed: { todos: [], worktrees: [...feed('northwind/shop', 'one').worktrees, ...feed('northwind/docs').worktrees] } }));
    const s = await sharing({ options: on });
    expect(s.says()).toBe('Adds the docs repository.');
    expect(s.button('Cancel')).toBeUndefined();
    expect(s.button('Stop sharing')).toBeDefined();
    await s.press('Update sharing');
    expect(s.change).toHaveBeenCalledWith({ kind: 'publish', options: on, scope: 'both' });
  });

  it('follows asking turned on elsewhere, and shares a change made here with it still on', async () => {
    engine.answer('team_preview', () => ({ scope: 'seen', feed: feed('northwind/shop', 'one') }));
    const s = await sharing({ options: on });
    await s.tick('Todos');
    await s.reads({ options: { ...on, agentAsks: true } });
    expect([s.box('Ask teammates about a PR').checked, s.box('Todos').checked]).toEqual([true, true]);
    expect(s.says()).toBe('Adds todos.');
    await s.press('Update sharing');
    expect(s.change).toHaveBeenCalledWith({ kind: 'publish', options: { ...on, todos: true, agentAsks: true }, scope: 'seen' });
  });

  it('says which repos suggest letting agents ask teammates, until they may', async () => {
    engine.answer('team_preview', () => ({ scope: 'seen', feed: feed('northwind/shop', 'one') }));
    const s = await sharing({ options: on, askingSuggested: ['northwind/shop'] });
    expect(s.host.textContent).toContain('Suggested by the team settings of northwind/shop.');
    await s.tick('Ask teammates about a PR');
    expect(s.host.textContent).not.toContain('Suggested by');
  });

  it('says why it can’t say, and tries again', async () => {
    let broken = true;
    engine.answer('team_preview', () => { if (broken) throw new Error('Wait for a configured project to finish loading.'); return { scope: 'seen', feed: feed('northwind/shop', 'one') }; });
    const s = await sharing({ options: on });
    expect(s.host.querySelector('[role=alert]')?.textContent).toBe('Wait for a configured project to finish loading.');
    broken = false;
    await s.press('Try again');
    expect(s.host.querySelector('[role=alert]')).toBeNull();
    expect(s.host.textContent).toContain('1 session');
  });

  it('counts dashboards, and stops them, though nothing else is shared', async () => {
    const s = await sharing({ dashboards: 2 });
    expect(s.says()).toBe('Sharing 2 dashboards');
    expect(s.host.textContent).toContain('2 dashboards, each shared from its own menu');
    await s.press('Stop sharing');
    expect(s.change).toHaveBeenCalledWith({ kind: 'publish', options: NOTHING, scope: '' });
  });

  it('says nothing is left once the work goes, dashboards with it', async () => {
    engine.answer('team_preview', () => ({ scope: 'seen', feed: feed('northwind/shop', 'one') }));
    const s = await sharing({ options: on, dashboards: 2 });
    await s.tick('Share my work');
    expect(s.says()).toBe('Stops sharing everything from this computer.');
    expect(s.host.querySelector('.ca-share-none')?.textContent).toBe('Nothing from this computer.');
    await s.press('Update sharing');
    expect(s.change).toHaveBeenCalledWith({ kind: 'publish', options: NOTHING, scope: '' });
  });

  it('leaves out a tick that was kept under a choice that’s off', async () => {
    engine.answer('team_preview', () => ({ scope: 'seen', feed: feed('northwind/shop', 'one') }));
    const s = await sharing({ options: { ...on, files: true } });
    await s.tick('Conversations');
    expect(s.box('Pictures and files').checked).toBe(false);
    expect(s.says()).toBe('Adds conversations.');
  });

  it('shares bots by how much is picked, and leaves protected accounts as they were', async () => {
    engine.answer('team_preview', () => ({ scope: 'seen', feed: feed('northwind/shop', 'one') }));
    const s = await sharing({ options: { ...on, titlesOnly: true }, boundaries: [{ name: 'Kept', shared: false }] });
    expect([s.level('Bots')!.on, s.level('Protected accounts')!.on]).toEqual(['Titles', 'Titles']);
    expect(s.level('Protected accounts')!.off).toEqual(['Everything']);
    await s.pick('Bots', 'Everything');
    expect(s.says()).toBe('Adds bots in full.');
    await s.press('Update sharing');
    expect(s.change).toHaveBeenCalledWith({ kind: 'publish', options: { ...on, titlesOnly: true, bots: 'all' }, scope: 'seen' });
  });

  it('never lists the bots themselves for a change to something else', async () => {
    engine.answer('team_preview', () => ({ scope: 'seen', feed: feed('northwind/shop', 'one') }));
    const s = await sharing({ options: { ...on, titlesOnly: true } });
    await s.tick('Todos');
    await s.press('Update sharing');
    expect(s.change).toHaveBeenCalledWith({ kind: 'publish', options: { ...on, titlesOnly: true, todos: true }, scope: 'seen' });
    await s.pick('Bots', 'Titles');
    expect(s.says()).toBe('Adds your bots’ own sessions by title.');
  });

  it('has no protected accounts to choose for with no boundary, and no titles without titles', async () => {
    engine.answer('team_preview', () => ({ scope: 'seen', feed: feed('northwind/shop', 'one') }));
    const s = await sharing({ options: { ...on, bots: 'titles' } });
    expect(s.level('Protected accounts')).toBeUndefined();
    await s.tick('Session titles');
    expect(s.level('Bots')).toEqual({ on: 'Nothing', off: ['Titles'] });
    expect(s.says()).toBe('Takes away titles and bots.');
  });

  it('keeps protected accounts’ row till a change to it is saved, though no boundary is left', async () => {
    engine.answer('team_preview', () => ({ scope: 'seen', feed: feed('northwind/shop', 'one') }));
    const s = await sharing({ options: { ...on, titlesOnly: true } });
    await s.pick('Protected accounts', 'Nothing');
    expect(s.level('Protected accounts')?.on).toBe('Nothing');
    await s.press('Update sharing');
    expect(s.level('Protected accounts')).toBeUndefined();
  });

  it('is off, with nothing to stop, when nothing is shared', async () => {
    const s = await sharing({});
    expect(s.says()).toBe('Not sharing');
    expect(s.button('Stop sharing')).toBeUndefined();
    expect(engine.sent('team_preview')).toEqual([]);
    await s.press('Preview sharing sessions');
    expect(s.says()).toBe('Starts sharing your work, with titles, conversations and helpers.');
    expect(s.change).not.toHaveBeenCalled();
  });
});
