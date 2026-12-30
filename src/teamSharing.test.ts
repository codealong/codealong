import { describe, expect, it } from 'vitest';
import { changeSaid, inEffect, newRepos, NOTHING, seenRepos, seenStatus, USUAL } from './teamSharing';
import type { ProjectFeed, PublishOptions, SharedSession } from './types';

const options = (over: Partial<PublishOptions> = {}) => inEffect({ ...NOTHING, ...over });
const session = (id: string, at: number, parent?: string): SharedSession => ({ id, title: id, status: 'idle', at, conversation: true, parent });
const feed = (...trees: [string, string, SharedSession[]][]): ProjectFeed => ({ todos: [], worktrees: trees.map(([id, repo, sessions]) => ({ id, repo, branch: id, pr: null, sessions })) });

describe('what the choices come to', () => {
  it('leaves out one whose own choice is off, so it can’t come on with it later', () => {
    expect(options({ activity: true, files: true, titlesOnly: true })).toEqual({ ...NOTHING, activity: true });
    expect(options({ activity: true, conversations: true, files: true }).files).toBe(true);
    expect(inEffect({ ...NOTHING, ...USUAL, activity: false, agentAsks: true })).toEqual(NOTHING);
  });

  it('takes one an older team never heard of for off', () => {
    expect(inEffect({ activity: true, titles: true, conversations: true, helpers: false, todos: false } as PublishOptions)).toEqual(options({ activity: true, titles: true, conversations: true }));
  });
});

describe('what a change is said to do', () => {
  const now = options({ activity: true, titles: true, todos: true });

  it('says nothing when nothing changes', () => {
    expect(changeSaid(now, now, [])).toBeNull();
    expect(changeSaid(NOTHING, NOTHING, [])).toBeNull();
  });

  it('names what it starts, adds and takes away', () => {
    expect(changeSaid(NOTHING, options(USUAL), [])).toBe('Starts sharing your work, with titles, conversations and helpers.');
    expect(changeSaid(NOTHING, options({ activity: true }), [])).toBe('Starts sharing your work.');
    expect(changeSaid(now, options({ activity: true, titles: true, conversations: true, files: true }), [])).toBe('Adds conversations and files. Takes away todos.');
    expect(changeSaid(now, NOTHING, [])).toBe('Stops sharing everything from this computer.');
  });

  it('names a repository the project took in, with no choice changed', () => {
    expect(changeSaid(now, now, ['northwind/docs'])).toBe('Adds the docs repository.');
  });
});

describe('the repositories that wait to be approved', () => {
  it('are the ones not shared yet, each once', () => {
    const shared = feed(['a', 'northwind/shop', []]);
    expect(newRepos(feed(['a', 'northwind/shop', []], ['b', 'northwind/docs', []], ['c', 'northwind/docs', []]), shared)).toEqual(['northwind/docs']);
  });

  it('are none until it’s known what’s shared', () => {
    expect(newRepos(feed(['a', 'northwind/shop', []]), undefined)).toEqual([]);
  });
});

describe('the work as teammates see it', () => {
  const said = (f: ProjectFeed) => seenRepos(f).map((r) => [r.repo, r.sessions.map((s) => (s.helper ? '> ' : '') + s.session.id), r.rest.map((w) => w.id)]);

  it('puts a repository’s sessions newest first and its other worktrees after them, repositories with none last', () => {
    expect(said(feed(['idle', 'northwind/docs', []], ['main', 'northwind/shop', []], ['old', 'northwind/shop', [session('s1', 1)]], ['new', 'northwind/shop', [session('s2', 2)]]))).toEqual([
      ['northwind/shop', ['s2', 's1'], ['main']], ['northwind/docs', [], ['idle']],
    ]);
  });

  it('puts a helper under the session that started it, and says where it works only if that’s elsewhere', () => {
    const [shop] = seenRepos(feed(['a', 'northwind/shop', [session('lead', 1), session('here', 5, 'lead')]], ['b', 'northwind/shop', [session('there', 4, 'lead'), session('other', 3)]]));
    expect(shop.sessions.map((s) => [s.session.id, s.helper, s.elsewhere])).toEqual([['other', false, true], ['lead', false, true], ['here', true, false], ['there', true, true]]);
  });

  it('lists each session once, though two worktrees or a loop of helpers have it', () => {
    expect(said(feed(['a', 'northwind/shop', [session('s1', 1)]], ['b', 'northwind/shop', [session('s1', 1)]]))).toEqual([['northwind/shop', ['s1'], ['b']]]);
    expect(said(feed(['a', 'northwind/shop', [session('x', 2, 'y'), session('y', 1, 'x')]]))).toEqual([['northwind/shop', ['x', '> y'], []]]);
  });

  it('never shows one as waiting on them', () => {
    expect((['needs', 'error', 'unread', 'idle', 'working', 'stopped'] as const).map(seenStatus)).toEqual(['idle', 'idle', 'idle', 'idle', 'working', 'stopped']);
  });
});
