import { describe, expect, it } from 'vitest';
import { botsAsBefore, canShareAll, changeSaid, inEffect, levelOf, levelSays, newRepos, NOTHING, seenRepos, seenStatus, sharesSaid, USUAL } from './teamSharing';
import type { ProjectFeed, PublishOptions, ShareChoices, SharedSession } from './types';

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

describe('how much of bots and protected accounts is shared', () => {
  const all = options({ activity: true, titles: true, bots: 'all', protected: 'titles' });

  it('keeps a level, but by title only with titles, and none without the work', () => {
    expect([all.bots, all.protected, all.titlesOnly]).toEqual(['all', 'titles', true]);
    expect(inEffect({ ...all, titles: false })).toMatchObject({ bots: 'all', protected: 'off' });
    expect(inEffect({ ...all, activity: false })).toEqual(NOTHING);
  });

  it('leaves one that was never picked unsaid, as the older single choice had it', () => {
    const before = options({ activity: true, titles: true, titlesOnly: true });
    expect([levelOf(before, 'bots'), levelOf(before, 'protected'), botsAsBefore(before)]).toEqual(['titles', 'titles', true]);
    expect('bots' in before || 'protected' in before).toBe(false);
    // Picking one says nothing of the other: it stays by title here, and off where it was off.
    expect(levelOf(inEffect({ ...before, protected: 'off' }), 'bots')).toBe('titles');
    expect(levelOf(inEffect({ ...options({ activity: true, titles: true }), protected: 'titles' }), 'bots')).toBe('off');
  });

  it('is said as it goes up, down to titles, and away', () => {
    const none = options({ activity: true, titles: true });
    expect(changeSaid(none, all, [])).toBe('Adds bots in full and protected accounts by title.');
    expect(changeSaid(all, { ...all, bots: 'titles' }, [])).toBe('Leaves only titles of bots.');
    expect(changeSaid(all, { ...all, bots: 'off', protected: 'all' }, [])).toBe('Adds protected accounts in full. Takes away bots.');
    expect(changeSaid(all, all, [])).toBeNull();
  });

  it('says that picking titles lists the bots themselves, where only what they start was', () => {
    const before = options({ activity: true, titles: true, titlesOnly: true });
    expect(changeSaid(before, inEffect({ ...before, todos: true }), [])).toBe('Adds todos.');
    expect(changeSaid(before, inEffect({ ...before, bots: 'titles' }), [])).toBe('Adds your bots’ own sessions by title.');
  });

  it('offers everything of protected accounts only once a boundary shares with the team', () => {
    const kept = { name: 'Kept', shared: false }, client = { name: 'Client', shared: true };
    expect([canShareAll('bots', []), canShareAll('protected', [kept]), canShareAll('protected', [kept, client])]).toEqual([true, false, true]);
    expect(levelSays(all, 'protected', [kept])).toBe('For Everything, allow this team in Settings › Boundaries.');
    expect(levelSays({ ...all, protected: 'all' }, 'protected', [kept, client])).toBe('“Kept” stays by title until you allow this team in Settings › Boundaries.');
    // Its boundary was let go of after Everything was picked: what's shared now is the titles.
    expect(levelSays({ ...all, protected: 'all' }, 'protected', [kept])).toBe('“Kept” stays by title until you allow this team in Settings › Boundaries.');
    expect(levelSays({ ...all, titles: false, protected: 'all' }, 'protected', [kept, client])).toBe('“Kept” stays out until you allow this team in Settings › Boundaries.');
    expect(levelSays({ ...all, protected: 'all' }, 'protected', [client])).toBe(levelSays(all, 'bots', []));
  });

  it('is told of a teammate’s computer, an older one’s single choice as both by title', () => {
    const of = (over: Partial<ShareChoices>) => sharesSaid({ ...NOTHING, files: false, titlesOnly: false, bots: 'off', protected: 'off', ...over }).slice(-2).map((c) => c.says);
    expect(of({ titlesOnly: true })).toEqual(['Bots: by title only', 'Protected accounts: by title only']);
    expect(of({ titlesOnly: true, bots: 'all' })).toEqual(['Bots: shared', 'Protected accounts: not shared']);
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
