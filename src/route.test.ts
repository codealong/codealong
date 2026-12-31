import { describe, expect, it } from 'vitest';
import { agoPhrase } from './format';
import { alreadyOnWords, duplicateOf, rankedBy, resolveSuggestedAgent, routeChoice, routeDone, sameStart, startAgentOf, suggestedChoice, suggestions, suggestionWords, sureness, todoLaneFor, todoTitle, toSessionSuggestion, worthRouting, type Suggestion, type SuggestionContext } from './route';
import { agentOptions, autoPick, startHappens, startTitleWords, startWhereWords } from './start';
import { joinsWork } from './reusable';
import * as fx from './testing/fixtures';
import type { Board, Lane, Route, Session, TeammatePick } from './types';

const session = (key: string, status: Session['status'], extra: Partial<Session> = {}): Session => fx.session({ key, status, title: key, ...extra });
// Reusable unless it says otherwise, so new work can start in any of them.
const lane = (id: string, sessions: Session[], repo = id, extra: Partial<Lane> = { reuse: 'open' }): Lane => fx.lane({ id, sessions, callsign: id, repo, project: 'P', lastActivity: 0, ...extra });
const board = (lanes: Lane[]): Board => fx.board({ lanes });

const b = board([lane('/api', [session('s:fix', 'unread'), session('s:ask', 'needs')]), lane('/web', [session('s:copy', 'working')])]);

/** Where a suggestion goes, for one that goes to a worktree. */
const laneId = (s: Suggestion) => (s.kind === 'look' || s.kind === 'bot' ? null : s.lane.id);

const route = (r: Partial<Route>): Route => ({
  action: 'start',
  actions: [],
  sessions: [],
  noSession: 0,
  lanes: [],
  repos: [],
  ownWorktree: 0,
  ownWorktreeAsked: 0,
  habit: { new: 0, of: 0 },
  duplicate: null,
  model: 'jev-1.13.0',
  ms: 200,
  inputTokens: 1000,
  ...r,
});

/** The suggestions for a route, its worktree picks summed by repo as the engine sums them
 *  (route.rs `read`) when it gives no repos of its own. */
const suggest = (r: Route, on: Board, isolatesIn: string[] = []) => {
  const sums = new Map<string, number>();
  for (const pick of r.lanes) {
    const l = on.lanes.find((x) => x.id === pick.id);
    if (l) sums.set(`${l.project}/${l.repo}`, (sums.get(`${l.project}/${l.repo}`) ?? 0) + pick.p);
  }
  const repos = r.repos.length > 0 ? r.repos : [...sums].map(([id, p]) => ({ id, p })).sort((x, y) => y.p - x.p);
  return suggestions({ ...r, repos }, on, isolatesIn);
};

const rows = (r: Route) => suggest(r, b).map((s) => [s.key, Math.round(s.p * 100) / 100]);

describe('the routing log', () => {
  it('keeps each suggestion as what it does and to which session or worktree', () => {
    const r = route({
      action: 'send',
      actions: [
        ['send', 0.7],
        ['start', 0.3],
      ],
      sessions: [{ id: 's:fix', p: 0.9 }],
      lanes: [{ id: '/api', p: 0.8 }],
    });
    expect(suggest(r, b).map(routeChoice)).toEqual([
      { kind: 'send', target: 's:fix', p: expect.closeTo(0.63) },
      { kind: 'start', target: '/api', newWorktree: false, p: expect.closeTo(0.24) },
    ]);
  });

  it('keeps what doing one did: ⌥ on a send shows the session instead', () => {
    const send = toSessionSuggestion(b.lanes[0], b.lanes[0].sessions[0], 0.5);
    expect(routeDone(send, false)).toEqual({ kind: 'send', target: 's:fix' });
    expect(routeDone(send, true)).toEqual({ kind: 'open', target: 's:fix' });
    expect(routeDone(toSessionSuggestion(b.lanes[0], b.lanes[0].sessions[1], 0.5), false)).toEqual({ kind: 'open', target: 's:ask' });
  });
});

describe('suggestions', () => {
  it('sends to the likeliest session, offers starting new work when that could be meant, then more sessions', () => {
    const r = route({
      action: 'send',
      actions: [
        ['send', 0.7],
        ['start', 0.3],
      ],
      sessions: [
        { id: 's:fix', p: 0.9 },
        { id: 's:copy', p: 0.05 },
      ],
      noSession: 0.05,
      lanes: [{ id: '/api', p: 0.8 }],
    });
    expect(rows(r)).toEqual([
      ['send:s:fix', 0.63],
      ['start:/api', 0.24],
      ['send:s:copy', 0.03],
    ]);
  });

  it('fills up to five rows with more of the sessions Jev weighed, in its order, when they’re likely enough', () => {
    const many = board([lane('/api', ['a', 'b', 'c', 'd', 'e', 'f', 'g'].map((k) => session(k, 'idle')))]);
    const picks = [0.4, 0.2, 0.12, 0.1, 0.08, 0.06, 0.02].map((p, i) => ({ id: 'abcdefg'[i], p }));
    const r = route({ action: 'send', actions: [['send', 1]], sessions: picks, lanes: [{ id: '/api', p: 1 }] });
    expect(suggest(r, many).map((x) => x.key)).toEqual(['send:a', 'send:b', 'send:c', 'send:d', 'send:e']);
    // Not one Jev gave little chance.
    expect(suggest({ ...r, sessions: [picks[0], picks[6]] }, many).map((x) => x.key)).toEqual(['send:a']);
    // A search's more sessions are opened, as its first is.
    expect(suggest({ ...r, action: 'find', actions: [['find', 1]] }, many).every((x) => x.kind === 'open')).toBe(true);
  });

  it('opens a session that needs you instead of typing into it', () => {
    const r = route({ action: 'send', actions: [['send', 1]], sessions: [{ id: 's:ask', p: 1 }], lanes: [{ id: '/api', p: 1 }] });
    expect(suggest(r, b)[0]).toMatchObject({ kind: 'open', key: 'open:s:ask' });
  });

  it('sends the answer to a session whose reply asks you something', () => {
    const asking = board([lane('/api', [session('s:ask', 'needs', { asks: true, need: 'reply' })])]);
    const r = route({ action: 'send', actions: [['send', 1]], sessions: [{ id: 's:ask', p: 1 }], lanes: [{ id: '/api', p: 1 }] });
    expect(suggest(r, asking)[0]).toMatchObject({ kind: 'send', key: 'send:s:ask' });
    // And to one whose turn ended on a command in the background that looks stuck, or that's
    // stuck mid-turn: neither is at a prompt.
    const stuck = board([lane('/api', [session('s:ask', 'needs', { background: 'acme login --device', stalledSince: 1, need: 'stuck' })])]);
    expect(suggest(r, stuck)[0]).toMatchObject({ kind: 'send', key: 'send:s:ask' });
    const midTurn = board([lane('/api', [session('s:ask', 'needs', { stalledSince: 1, need: 'stuck' })])]);
    expect(suggest(r, midTurn)[0]).toMatchObject({ kind: 'send', key: 'send:s:ask' });
  });

  it('sends to a session you pick by the same rule (Send to)', () => {
    const [l] = b.lanes;
    expect(toSessionSuggestion(l, l.sessions[0], 0.3)).toMatchObject({ kind: 'send', key: 'send:s:fix', p: 0.3 });
    expect(toSessionSuggestion(l, l.sessions[1], 0)).toMatchObject({ kind: 'open', key: 'open:s:ask' });
    expect(toSessionSuggestion(l, { ...l.sessions[1], bot: { id: 'b-1', slug: 'atlas', name: 'Atlas', emoji: '', n: 1, current: true } }, 0.6)).toMatchObject({ kind: 'send', key: 'send:s:ask', p: 0.6 });
    expect(toSessionSuggestion(l, l.sessions[0], 0, true).kind).toBe('open');
  });

  it('starts new work in the likeliest repo, in a worktree of its own when it wants one', () => {
    const r = route({
      action: 'start',
      actions: [
        ['start', 0.9],
        ['send', 0.1],
      ],
      sessions: [{ id: 's:copy', p: 0.6 }],
      noSession: 0.4,
      lanes: [
        { id: '/web', p: 0.7 },
        { id: '/api', p: 0.3 },
      ],
      ownWorktree: 0.8,
    });
    const s = suggest(r, b);
    // The session Jev weighed comes after, though sending isn't likely. The next repo starts as
    // new work there does: the habit that wants a new worktree is the likeliest repo's
    // (route.rs `with_habit`).
    expect(s.map((x) => x.key)).toEqual(['start:new:P//web', 'start:/api', 'send:s:copy']);
    expect(s[0]).toMatchObject({ kind: 'start', newWorktree: true });
    // Two worktrees of one repo make one new-worktree row.
    const two = board([lane('/api', []), lane('/api-wt', [], '/api')]);
    expect(suggest({ ...r, lanes: [{ id: '/api', p: 0.6 }, { id: '/api-wt', p: 0.4 }] }, two).map((x) => x.key)).toEqual(['start:new:P//api']);
  });

  it('offers the session too when sending is a real possibility', () => {
    const r = route({
      action: 'start',
      actions: [
        ['start', 0.6],
        ['send', 0.4],
      ],
      sessions: [{ id: 's:copy', p: 0.8 }],
      lanes: [{ id: '/web', p: 1 }],
    });
    expect(rows(r)).toEqual([
      ['start:/web', 0.6],
      ['send:s:copy', 0.32],
    ]);
  });

  it('finds sessions to open', () => {
    const r = route({ action: 'find', actions: [['find', 0.9]], sessions: [{ id: 's:copy', p: 0.9 }], lanes: [{ id: '/web', p: 1 }] });
    expect(suggest(r, b).map((x) => [x.kind, x.key])).toEqual([['open', 'open:s:copy']]);
  });

  it('offers opening the session next when what’s typed may be a search for it, and sending to it when a search may be a prompt', () => {
    const sendFirst = route({
      action: 'send',
      actions: [
        ['send', 0.6],
        ['find', 0.3],
        ['start', 0.1],
      ],
      sessions: [{ id: 's:fix', p: 0.9 }],
      noSession: 0.1,
      lanes: [{ id: '/api', p: 1 }],
    });
    expect(rows(sendFirst)).toEqual([
      ['send:s:fix', 0.54],
      ['open:s:fix', 0.27],
    ]);
    const findFirst = route({
      ...sendFirst,
      action: 'find',
      actions: [
        ['find', 0.6],
        ['send', 0.3],
        ['start', 0.1],
      ],
    });
    expect(rows(findFirst)).toEqual([
      ['open:s:fix', 0.54],
      ['send:s:fix', 0.27],
    ]);
    // A session waiting on you is opened either way: one row.
    expect(rows({ ...findFirst, sessions: [{ id: 's:ask', p: 0.9 }] })).toEqual([['open:s:ask', 0.54]]);
    // Not when the other is unlikely.
    expect(rows({ ...sendFirst, actions: [['send', 0.9], ['find', 0.1]] }).map(([k]) => k)).toEqual(['send:s:fix']);
  });

  it('offers opening a session after new work when what’s typed may be a search for it', () => {
    const r = route({
      action: 'start',
      actions: [
        ['start', 0.6],
        ['find', 0.3],
        ['send', 0.1],
      ],
      sessions: [{ id: 's:copy', p: 0.8 }],
      noSession: 0.2,
      lanes: [{ id: '/web', p: 1 }],
    });
    expect(rows(r)).toEqual([
      ['start:/web', 0.6],
      ['open:s:copy', 0.24],
      ['send:s:copy', 0.08],
    ]);
  });

  it('suggests nothing for a search none of the sessions fits, so ⏎ opens what the search found', () => {
    const r = route({
      action: 'find',
      actions: [
        ['find', 0.6],
        ['start', 0.4],
      ],
      sessions: [{ id: 's:copy', p: 0.1 }],
      noSession: 0.9,
      lanes: [{ id: '/web', p: 1 }],
    });
    expect(rows(r)).toEqual([]);
  });

  it('keeps a note for later as a todo, with starting on it as the runner-up', () => {
    const r = route({
      action: 'todo',
      actions: [
        ['todo', 0.8],
        ['start', 0.2],
      ],
      lanes: [{ id: '/api', p: 1 }],
    });
    expect(suggest(r, b).map((x) => x.key)).toEqual(['todo:/api', 'start:/api']);
  });

  it('skips sessions and worktrees the board no longer has', () => {
    const r = route({ action: 'send', actions: [['send', 1]], sessions: [{ id: 'gone', p: 1 }], lanes: [{ id: '/gone', p: 1 }] });
    expect(suggest(r, b)).toEqual([]);
  });

  it('sends to a session on another machine Jev picked, as to one here', () => {
    const device = { name: 'Mac mini', short: 'abc', color: 'teal', online: true, lastSeen: null };
    const there = lane('@abc:/api', [session('@abc:s:deploy', 'idle'), session('@abc:s:asks', 'needs')], 'api', { reuse: 'open', device });
    const r = route({
      action: 'send',
      actions: [
        ['send', 0.8],
        ['start', 0.2],
      ],
      sessions: [
        { id: '@abc:s:deploy', p: 0.9 },
        { id: '@abc:s:asks', p: 0.4 },
      ],
      lanes: [{ id: '/api', p: 0.8 }],
    });
    const got = suggestions({ ...r, repos: [{ id: 'P//api', p: 0.8 }] }, b, [], [there]);
    expect(got.map((s) => [s.key, laneId(s)])).toEqual([
      ['send:@abc:s:deploy', '@abc:/api'],
      // One waiting on you there is shown, as one here is.
      ['open:@abc:s:asks', '@abc:/api'],
      // New work starts here.
      ['start:/api', '/api'],
    ]);
    // Without their worktrees, a pick there is skipped, and new work here is all that's left.
    expect(suggestions(r, b).map((s) => s.key)).toEqual(['start:/api']);
    expect(duplicateOf(route({ duplicate: { id: '@abc:s:deploy', p: 0.7 } }), b, [there])?.lane.id).toBe('@abc:/api');
    // A machine that doesn't let this one act on its sessions (remote control off there) has its
    // session shown, not sent to, and the same pick opened twice is one row.
    const shown = suggestions({ ...r, repos: [{ id: 'P//api', p: 0.8 }] }, b, [], [there], (s) => !s.key.startsWith('@abc:'));
    expect(shown.map((s) => s.key)).toEqual(['open:@abc:s:deploy', 'open:@abc:s:asks', 'start:/api']);
    expect(suggestionWords(shown[0], { now: fx.NOW, text: 'x', account: null, onModel: '', place: null, makesWorktree: false, terminal: 'Ghostty', behind: false, duplicate: null }).title).toBe('Open “@abc:s:deploy”');
  });
});

describe('a question that needs no repo', () => {
  const chats = lane('/chats', [], 'Chats', { project: 'Elsewhere', startsChats: true, hidden: true });
  const withChats = board([...b.lanes, chats]);
  const start = (noRepo: number, lanes = [{ id: '/api', p: 0.3 }]) => route({ action: 'start', actions: [['start', 1]], lanes, noRepo });

  it('starts a chat of its own when Jev reads it as needing none of the worktrees', () => {
    expect(suggest(start(0.6), withChats).map((x) => [x.key, laneId(x)])).toEqual([
      ['start:chat', '/chats'],
      ['start:/api', '/api'],
    ]);
    expect(suggest(start(0.6), withChats)[0]).toMatchObject({ kind: 'start', newWorktree: false, p: 0.6 });
  });

  it('offers a chat after the repo Jev likes better, when it’s likely too', () => {
    expect(suggest(start(0.2, [{ id: '/api', p: 0.7 }]), withChats).map((x) => x.key)).toEqual(['start:/api', 'start:chat']);
    expect(suggest(start(0.05, [{ id: '/api', p: 0.7 }]), withChats).map((x) => x.key)).toEqual(['start:/api']);
  });

  it('keeps a note that needs no repo as a todo in the chats, where starting on it would go', () => {
    const r = route({ action: 'todo', actions: [['todo', 0.9], ['start', 0.1]], noRepo: 1 });
    expect(suggest(r, withChats).map((x) => x.key)).toEqual(['todo:/chats', 'start:chat']);
  });

  it('goes by the repos where the board has no chats, or the Mac said nothing of them', () => {
    expect(suggest(start(0.6), b).map((x) => x.key)).toEqual(['start:/api']);
    expect(suggest(route({ action: 'start', actions: [['start', 1]], lanes: [{ id: '/api', p: 0.3 }] }), withChats).map((x) => x.key)).toEqual(['start:/api']);
  });
});

describe('new work in a repo', () => {
  const start = (lanes: { id: string; p: number }[], over: Partial<Route> = {}) => route({ action: 'start', actions: [['start', 1]], noSession: 1, lanes, ...over });
  const kept = (id: string, repo: string, extra: Partial<Lane> = {}) => lane(id, [], repo, extra);
  const repo = board([
    kept('/app', 'app', { origin: 'main', reuse: 'open' }),
    // Kept for its own piece of work, which landed: nothing uncommitted or unlanded.
    kept('/app-billing', 'app', { git: fx.git() }),
    kept('/app-2', 'app', { reuse: 'landed', lastActivity: 5 }),
    kept('/app-3', 'app', { reuse: 'free', lastActivity: 1 }),
    kept('/app-4', 'app', { reuse: 'free', lastActivity: 2 }),
    // A main checkout marked as kept for its own work, and a worktree of it.
    kept('/infra', 'infra', { origin: 'main' }),
    kept('/infra-tls', 'infra'),
  ]);
  const keys = (r: Route, on = repo, isolatesIn: string[] = []) => suggest(r, on, isolatesIn).map((x) => x.key);

  it('starts where the start row starts in the repo, whichever of its worktrees Jev liked', () => {
    // The repo's main checkout holds work, so a reusable worktree ready for new work: free before
    // landed, and of the free ones the latest active (quick.ts `startLaneIn`).
    for (const lanes of [[{ id: '/app-billing', p: 0.9 }], [{ id: '/app-billing', p: 0.6 }, { id: '/app-2', p: 0.3 }], [{ id: '/app-3', p: 0.9 }], [{ id: '/app', p: 0.9 }]]) {
      expect(keys(start(lanes))).toEqual(['start:/app-4']);
    }
    // Where the place moves the session out of the main checkout before it changes anything,
    // there, as the start row does.
    expect(keys(start([{ id: '/app-3', p: 0.9 }]), repo, ['/app'])).toEqual(['start:/app']);
  });

  it('is as sure as Jev is of the repo', () => {
    const r = start([{ id: '/app-3', p: 0.3 }], { repos: [{ id: 'P/app', p: 0.9 }] });
    expect(suggest(r, repo)[0]).toMatchObject({ key: 'start:/app-4', p: 0.9 });
  });

  it('offers the next likeliest repo after it, when that’s likely too', () => {
    expect(keys(start([{ id: '/app-3', p: 0.4 }, { id: '/infra-tls', p: 0.35 }, { id: '/app-2', p: 0.25 }]))).toEqual(['start:/app-4', 'start:new:P/infra']);
    expect(keys(start([{ id: '/app-3', p: 0.9 }, { id: '/infra-tls', p: 0.1 }]))).toEqual(['start:/app-4']);
  });

  it('joins the work under way in a worktree only when Jev is sure of it, and never in the main checkout', () => {
    const busy = board([
      ...repo.lanes,
      kept('/app-5', 'app', { reuse: 'review', lastActivity: 9 }),
      // Kept for its own piece of work: a PR open, changes not yet committed (after its PR
      // merged too), an agent at work, commits not on the default branch, and a PR that merged.
      kept('/app-pr', 'app', { pr: fx.pr() }),
      kept('/app-wip', 'app', { git: fx.git({ dirty: 2 }) }),
      kept('/app-wip-merged', 'app', { pr: fx.pr({ state: 'merged' }), git: fx.git({ dirty: 1 }) }),
      kept('/app-busy', 'app', { sessions: [session('s:busy', 'working')] }),
      kept('/app-ahead', 'app', { git: fx.git({ baseAhead: 3 }) }),
      kept('/app-merged', 'app', { pr: fx.pr({ state: 'merged' }), git: fx.git({ baseAhead: 3 }) }),
      // An agent that worked there before it took its latest work, and one that's done.
      kept('/app-earlier', 'app', { sessions: [session('s:old', 'working', { earlier: true }), session('s:done', 'idle')] }),
    ]);
    for (const id of ['/app-5', '/app-pr', '/app-wip', '/app-wip-merged', '/app-busy', '/app-ahead']) {
      expect(suggest(start([{ id, p: 0.8 }]), busy)[0]).toMatchObject({ key: `start:${id}`, newWorktree: false, p: 0.8 });
    }
    // Less sure, Jev matched the repo more than the work: where the repo starts it.
    expect(keys(start([{ id: '/app-5', p: 0.6 }]), busy)[0]).toBe('start:/app-4');
    // A worktree that holds no work has none to join, the main checkout's is the repo's, and a
    // worktree asked for is a worktree of its own.
    // Chats have none either: an app's folder of them, a session at work in one of its chats.
    expect(joinsWork(kept('/chat-app', 'chat-app', { chats: true, sessions: [session('s:chat', 'working')] }))).toBe(false);
    for (const id of ['/app-merged', '/app-earlier', '/app-billing', '/app-3', '/app']) expect(keys(start([{ id, p: 0.9 }]), busy)[0]).toBe('start:/app-4');
    expect(keys(start([{ id: '/app-5', p: 0.9 }], { ownWorktree: 0.9 }), busy)[0]).toBe('start:new:P/app');
  });

  it('offers the rest of the repo after the worktree it joins, when the work may be new work there instead', () => {
    const busy = board([...repo.lanes, kept('/app-5', 'app', { reuse: 'review' })]);
    const s = suggest(start([{ id: '/app-5', p: 0.75 }, { id: '/app-3', p: 0.25 }]), busy);
    expect(s.map((x) => [x.key, Math.round(x.p * 100) / 100])).toEqual([
      ['start:/app-5', 0.75],
      ['start:/app-4', 0.25],
    ]);
    expect(keys(start([{ id: '/app-5', p: 0.9 }, { id: '/app-3', p: 0.1 }]), busy)).toEqual(['start:/app-5']);
  });

  it('starts in the main checkout when nothing is free, and in a new worktree only where nothing is reusable', () => {
    const none = board(repo.lanes.filter((l) => l.reuse !== 'free' && l.reuse !== 'landed'));
    expect(suggest(start([{ id: '/app-billing', p: 0.9 }]), none)[0]).toMatchObject({ key: 'start:/app', newWorktree: false });
    const s = suggest(start([{ id: '/infra-tls', p: 0.9 }]), repo);
    expect(s[0]).toMatchObject({ key: 'start:new:P/infra', newWorktree: true });
    expect(laneId(s[0])).toBe('/infra');
  });

  it('links a todo to the worktree whose work it joins, else to the repo’s main checkout', () => {
    const later = (lanes: { id: string; p: number }[]) => route({ action: 'todo', actions: [['todo', 1]], lanes });
    expect(keys(later([{ id: '/app-3', p: 0.9 }]))[0]).toBe('todo:/app');
    const busy = board([...repo.lanes, kept('/app-5', 'app', { reuse: 'open' })]);
    expect(keys(later([{ id: '/app-5', p: 0.9 }]), busy)[0]).toBe('todo:/app-5');
    // A repo of plain folders has no main checkout: the folder, and starting on it starts there,
    // with no checkout to make a new worktree from.
    const notes = board([kept('/notes', 'notes', { origin: 'folder' })]);
    expect(keys(later([{ id: '/notes', p: 1 }]), notes)).toEqual(['todo:/notes', 'start:/notes']);
    expect(suggest(start([{ id: '/notes', p: 1 }], { ownWorktree: 0.9 }), notes)[0]).toMatchObject({ key: 'start:/notes', newWorktree: false });
  });

  it('links a todo saved from a start’s menu as a todo Jev suggests links', () => {
    const busy = board([...repo.lanes, kept('/app-5', 'app', { reuse: 'open' })]);
    const at = (id: string) => busy.lanes.find((l) => l.id === id)!;
    expect(todoLaneFor(at('/app-4'), busy.lanes).id).toBe('/app');
    expect(todoLaneFor(at('/app-5'), busy.lanes).id).toBe('/app-5');
    expect(todoLaneFor(at('/app'), busy.lanes).id).toBe('/app');
  });
});

describe('sameStart', () => {
  const at = { laneId: '/api', newWorktree: false, account: 'work', model: 'opus', effort: null, place: 'terminal' as const };
  it('is the same start only in the same worktree, on the same account, model, effort and place', () => {
    expect(sameStart(at, { ...at })).toBe(true);
    expect(sameStart(at, { ...at, laneId: '/web' })).toBe(false);
    expect(sameStart(at, { ...at, newWorktree: true })).toBe(false);
    expect(sameStart(at, { ...at, account: 'home' })).toBe(false);
    expect(sameStart(at, { ...at, model: 'sonnet' })).toBe(false);
    expect(sameStart(at, { ...at, effort: 'high' })).toBe(false);
    expect(sameStart(at, { ...at, place: 'background' })).toBe(false);
  });
});

describe('sureness', () => {
  it('reads probabilities as words', () => {
    expect([sureness(0.9), sureness(0.5), sureness(0.2)]).toEqual(['sure', 'likely', 'unsure']);
  });
});

describe('worthRouting', () => {
  it('asks about a few words, not a search word', () => {
    expect(worthRouting('login')).toBe(false);
    expect(worthRouting('fix it')).toBe(false);
    expect(worthRouting('make the login button blue')).toBe(true);
  });
});

describe('todoTitle', () => {
  it('drops the lead-in and keeps the first line', () => {
    expect(todoTitle('todo: rotate the API keys\nmore')).toBe('Rotate the API keys');
    expect(todoTitle('later, look at flaky tests')).toBe('Look at flaky tests');
    expect(todoTitle('Remember to email Sam')).toBe('Email Sam');
  });
});

describe('a teammate already on it', () => {
  const sam: TeammatePick = { key: 'team:r:o:s', project: 'P', person: 'Sam', title: 'Checkout retry', repo: 'northwind/shop', branch: 'checkout-retry', lastActivity: fx.NOW - 2 * 3_600_000, p: 0.8 };
  const start = (over: Partial<Route> = {}) => route({ action: 'start', actions: [['start', 0.9], ['send', 0.1]], lanes: [{ id: '/api', p: 0.9 }], teammate: sam, ...over });
  const ctx: SuggestionContext = { now: fx.NOW, text: 'retry failed checkouts', account: 'work', onModel: '', place: 'terminal', makesWorktree: false, terminal: 'Ghostty', behind: false, duplicate: null, teammate: sam };

  it('is offered to look at after the start, which stays first', () => {
    const got = suggest(start(), b);
    expect(got.map((s) => s.key)).toEqual(['start:/api', 'look:team:r:o:s']);
    expect(got[1]).toMatchObject({ kind: 'look', teammate: sam, p: 0.8 });
    expect(suggest(start({ teammate: null }), b).map((s) => s.key)).toEqual(['start:/api']);
    // One of your own is offered to send to as well, before it.
    expect(suggest(start({ duplicate: { id: 's:copy', p: 0.7 } }), b).map((s) => s.key)).toEqual(['start:/api', 'send:s:copy', 'look:team:r:o:s']);
    // Nothing to send to, so it's no answer to a message to a session.
    expect(suggest(start({ action: 'send', actions: [['send', 0.9]], sessions: [{ id: 's:copy', p: 0.9 }] }), b).map((s) => s.kind)).not.toContain('look');
  });

  it('leads the start’s row, with yours where both may be on it, and says where it is', () => {
    const [first, look] = suggest(start(), b);
    expect(suggestionWords(first, ctx).why).toBe('Sam’s “Checkout retry” may already be on this. Starts work in /api in Ghostty. It joins the work under way there.');
    expect(suggestionWords(first, { ...ctx, duplicate: { session: { title: 'Login work' } } }).why).toMatch(/^“Login work” and Sam’s “Checkout retry” may already be on this\. /);
    expect(suggestionWords(look, ctx)).toEqual({ icon: 'users', title: 'Look at Sam’s “Checkout retry”', why: 'It may already be this work. Active 2h ago. Your prompt stays here.', where: 'shop · checkout-retry' });
    expect(alreadyOnWords(null, sam)).toBe('Sam’s “Checkout retry” (shop) may already be doing this.');
    expect(alreadyOnWords(null, null)).toBe('');
  });

  it('is kept in the routing log as neither a send nor a start', () => {
    const [, look] = suggest(start(), b);
    expect(routeChoice(look)).toEqual({ kind: 'other', target: null, p: 0.8 });
  });
});

describe('duplicates', () => {
  it('offers sending to the session already on it, right after starting', () => {
    const r = route({
      action: 'start',
      actions: [['start', 0.9]],
      sessions: [],
      lanes: [
        { id: '/web', p: 0.7 },
        { id: '/api', p: 0.3 },
      ],
      duplicate: { id: 's:copy', p: 0.7 },
    });
    expect(suggest(r, b).map((x) => x.key)).toEqual(['start:/web', 'send:s:copy', 'start:/api']);
    expect(duplicateOf(r, b)?.session.key).toBe('s:copy');
    expect(duplicateOf(route({ duplicate: { id: 'gone', p: 1 } }), b)).toBeNull();
  });
});

describe('rankedBy', () => {
  it('puts the sessions Jev scored first, in its order, and keeps the rest as found', () => {
    const found = ['a', 'b', 'c', 'd'].map((k) => ({ session: session(k, 'idle') }));
    const r = route({ sessions: [{ id: 'c', p: 0.6 }, { id: 'a', p: 0.3 }, { id: 'zz', p: 0.1 }] });
    expect(rankedBy(found, r).map((x) => x.session.key)).toEqual(['c', 'a', 'b', 'd']);
    expect(rankedBy(found, null).map((x) => x.session.key)).toEqual(['a', 'b', 'c', 'd']);
    // A search's first is ⏎'s, and stays.
    expect(rankedBy(found, r, true).map((x) => x.session.key)).toEqual(['a', 'c', 'b', 'd']);
    expect(rankedBy([], r, true)).toEqual([]);
  });

});

// A suggestion's row, pinned as it reads for each kind and each state its session can be in.
describe('suggestionWords', () => {
  const NOW = fx.NOW;
  const ctx = (over: Partial<SuggestionContext> = {}): SuggestionContext => ({ now: NOW, text: 'later: fix the login page', account: 'work', onModel: '', place: 'terminal', makesWorktree: true, terminal: 'Ghostty', behind: false, duplicate: null, ...over });
  const at = lane('/api', [], 'api', { reuse: 'open', callsign: 'api', project: 'P' });
  const send = (over: Partial<Session>): Suggestion => ({ kind: 'send', key: 'k', lane: at, session: fx.session({ title: 'Fix it', account: 'work', startedAt: null, ...over }), p: 1 });
  const open = (over: Partial<Session>): Suggestion => ({ kind: 'open', key: 'k', lane: at, session: fx.session({ title: 'Fix it', account: 'work', startedAt: null, ...over }), p: 1 });
  const start = (l: Lane, newWorktree = false): Suggestion => ({ kind: 'start', key: 'k', lane: l, newWorktree, p: 1 });

  it('says why it starts on an account connected to the service the work needs', () => {
    const chats = lane('/chats', [], 'Chats', { project: 'Elsewhere', startsChats: true, callsign: 'Chats' });
    const needing = (l: Lane): Suggestion => ({ kind: 'start', key: 'k', lane: l, newWorktree: false, p: 1, needs: { name: 'Gmail', accounts: ['work', 'codex'] } });
    expect(suggestionWords(needing(chats), ctx()).why).toBe('Starts work in a folder of its own in Ghostty. work is connected to Gmail.');
    expect(suggestionWords(needing(at), ctx()).why).toMatch(/ work is connected to Gmail\. It joins the work under way there\.$/);
    // On an account that isn't (one picked by hand), it says nothing of it.
    expect(suggestionWords(needing(chats), ctx({ account: 'home' })).why).toBe('Starts home in a folder of its own in Ghostty.');
  });

  it('says a chat starts in a folder of its own', () => {
    const chats = lane('/chats', [], 'Chats', { project: 'Elsewhere', startsChats: true, callsign: 'Chats' });
    expect(suggestionWords(start(chats, true), ctx())).toEqual({ icon: 'message-circle', title: 'Start a general chat', why: 'Starts work in a folder of its own in Ghostty.', where: 'General chat' });
    expect(suggestionWords(start(chats), ctx({ place: 'claude-app' })).why).toBe('The Claude app opens a new session in a folder of its own with this prompt filled in.');
  });

  it('says where a session is, and how old it is first', () => {
    const w = suggestionWords(send({ live: true, startedAt: NOW - 3 * 3_600_000 }), ctx());
    expect(w).toEqual({ icon: 'send', title: 'Send to “Fix it”', why: `Started ${agoPhrase(NOW - 3 * 3_600_000, NOW)}. It gets this as its next message.`, where: 'work · api' });
  });

  it('says how a sent prompt reaches the session', () => {
    expect(suggestionWords(send({ live: false, harness: 'claude', surface: 'cli' }), ctx()).why).toBe('It isn’t running: it resumes in a new terminal with this prompt.');
    expect(suggestionWords(send({ live: false, harness: 'claude', surface: 'cli', bot: { id: 'b-1', slug: 'atlas', name: 'Atlas', emoji: '', n: 1, current: true } }), ctx()).why).toBe('It isn’t running: Codealong resumes it out of sight with this message.');
    expect(suggestionWords(send({ live: true, status: 'needs', bot: { id: 'b-1', slug: 'atlas', name: 'Atlas', emoji: '', n: 1, current: true } }), ctx()).why).toBe('It’s waiting on you, so this queues for it once that’s answered.');
    expect(suggestionWords(send({ live: false, harness: 'codex', surface: 'cli' }), ctx()).why).toBe('It isn’t running: it resumes in a new terminal with this prompt.');
    expect(suggestionWords(send({ live: false, harness: 'claude', surface: 'app' }), ctx()).why).toBe('It isn’t running: it opens with this prompt ready to send.');
    expect(suggestionWords(send({ live: true, status: 'working' }), ctx()).why).toBe('It’s working, so this waits for its turn to end.');
    expect(suggestionWords(send({ live: true, harness: 'claude', surface: 'app' }), ctx()).why).toBe('It gets this as a message from another session, in the Claude app.');
  });

  it('answers a session that waits on you, and opens one that doesn’t', () => {
    expect(suggestionWords(open({ status: 'needs' }), ctx())).toEqual({ icon: 'external', title: 'Answer “Fix it”', why: 'It’s waiting on you, so Codealong shows it and you answer there.', where: 'work · api' });
    expect(suggestionWords(open({ headline: '`work` asks you · Fix the test' }), ctx())).toEqual({ icon: 'external', title: 'Open “Fix it”', why: 'asks you · Fix the test', where: 'work · api' });
  });

  it('saves a todo titled from what’s typed', () => {
    expect(suggestionWords({ kind: 'todo', key: 'k', lane: at, p: 1 }, ctx())).toEqual({ icon: 'list-check', title: 'Save as a todo: “Fix the login page”', why: 'In P, linked to api. Start it when you’re ready.', where: 'api' });
  });

  it('says how new work starts in each place', () => {
    const free = lane('/api', [], 'api', { reuse: 'free', callsign: 'api', project: 'P' });
    expect(suggestionWords(start(free), ctx({ onModel: ' on Opus' }))).toEqual({ icon: 'plus', title: 'Start in api', why: 'Starts work on Opus in api in Ghostty. It holds no work now.', where: 'P · api' });
    expect(suggestionWords(start(free), ctx({ place: 'background' })).why).toBe('Starts work in api in the background. It holds no work now.');
    expect(suggestionWords(start(free), ctx({ place: 'codealong', account: null })).why).toBe('Codealong runs a session in api. It holds no work now.');
    expect(suggestionWords(start(free), ctx({ place: 'claude-app' })).why).toBe('The Claude app opens a new session in api with this prompt filled in. It holds no work now.');
    expect(suggestionWords(start(free), ctx({ place: 'codex-app' })).why).toBe('The Codex app starts a new thread in api on this prompt. It holds no work now.');
    expect(suggestionWords(start(free), ctx({ place: 'background', behind: true })).why).toBe('Starts work in api in Ghostty, behind your windows. It holds no work now.');
  });

  // So the start ⌘⏎ makes can be read against the suggestions above it.
  it('says a start as the start row says the same start', () => {
    const main = lane('/api', [], 'api', { reuse: 'free', callsign: 'api', project: 'P', origin: 'main' });
    const said = suggestionWords(start(main), ctx({ place: 'background', onModel: ' on Opus' }));
    const row = startHappens({ lane: main, account: 'work', place: 'background', mac: null, reading: false, newWorktree: false, onModel: ' on Opus', prompted: true, terminal: 'Ghostty', behind: false });
    expect(said).toEqual({ icon: 'plus', title: 'Start in api (main)', why: 'Starts work on Opus in api in the background. It holds no work now.', where: 'P · api' });
    expect(row).toBe('Starts work on Opus in api in the background. Attach a terminal any time.');
    expect([startTitleWords(main, false), startWhereWords(main)]).toEqual([said.title, said.where]);
  });

  it('makes a new worktree only where the harness does', () => {
    const main = lane('/api', [], 'api', { reuse: 'free', callsign: 'api', project: 'P', origin: 'main' });
    expect(suggestionWords(start(main, true), ctx({ place: 'background' }))).toEqual({ icon: 'plus', title: 'Start in a new worktree of api', why: 'Claude Code makes a new worktree of api and starts work there in the background.', where: 'P · api' });
    expect(suggestionWords(start(main, true), ctx({ makesWorktree: false }))).toEqual({ icon: 'plus', title: 'Start in api (main)', why: 'Starts work in api in Ghostty. It holds no work now.', where: 'P · api' });
  });

  it('says what the worktree holds, and warns first of a session that may be on it', () => {
    const with_ = (reuse: Lane['reuse'], origin: Lane['origin'] = 'script') => lane('/api', [], 'api', { reuse, origin, callsign: 'api', project: 'P' });
    expect(suggestionWords(start(with_('landed')), ctx()).why).toBe('Starts work in api in Ghostty. Its last work landed.');
    expect(suggestionWords(start(with_('open')), ctx()).why).toBe('Starts work in api in Ghostty. It joins the work under way there.');
    expect(suggestionWords(start(with_('open', 'main')), ctx()).why).toBe('Starts work in api in Ghostty.');
    expect(suggestionWords(start(with_(undefined)), ctx()).why).toBe('Starts work in api in Ghostty.');
    // One kept for its own piece of work, with that work under way.
    expect(suggestionWords(start({ ...with_(undefined), pr: fx.pr() }), ctx()).why).toBe('Starts work in api in Ghostty. It joins the work under way there.');
    expect(suggestionWords(start(with_('free')), ctx({ duplicate: { session: { title: 'Login work' } } })).why).toBe('“Login work” may already be on this. Starts work in api in Ghostty. It holds no work now.');
  });
});

describe('alreadyOnWords', () => {
  it('names the session that may already be doing it, or nothing', () => {
    expect(alreadyOnWords({ lane: { callsign: 'api' }, session: { title: 'Login work', account: 'work' } })).toBe('“Login work” (work · api) may already be doing this.');
    expect(alreadyOnWords(null)).toBe('');
  });
});

describe('resolveSuggestedAgent', () => {
  const ghostty = { place: 'terminal' as const, label: 'Ghostty' };
  const claudeApp = { place: 'claude-app' as const, label: 'Claude app' };
  const models = [
    { id: 'opus', label: 'Opus' },
    { id: 'sonnet', label: 'Sonnet' },
    { id: 'gpt-5', label: 'GPT-5' },
  ];
  const efforts = [{ id: 'high', label: 'High' }];
  const accounts = [
    fx.startAccount({ name: 'claude', places: [claudeApp, ghostty], models: [{ id: 'opus', label: 'Opus' }], efforts, worktree: true }),
    fx.startAccount({ name: 'claude2', places: [ghostty], models: [{ id: 'opus', label: 'Opus' }, { id: 'sonnet', label: 'Sonnet' }], efforts, worktree: true }),
    fx.startAccount({ name: 'codex', harness: 'codex', places: [ghostty], models: [{ id: 'gpt-5', label: 'GPT-5' }], efforts: [], worktree: false }),
  ];

  it('attaches Jev’s top agent pick to start suggestions and resolves it to an account with room', () => {
    const r = route({
      action: 'start',
      actions: [['start', 1]],
      lanes: [{ id: '/api', p: 1 }],
      agents: [{ account: 'claude', model: 'opus', p: 0.8 }],
    });
    expect(suggest(r, b)[0]).toMatchObject({ kind: 'start', agent: 'claude:opus' });
    // The panel asks for the same agent, for where its place starts (Quick.tsx `isolatedFor`).
    expect(startAgentOf(r)).toEqual({ agent: 'claude:opus' });
    expect(startAgentOf(route({}))).toEqual({});
    // claude is near its limit, so resolveSuggestedAgent picks claude2 on opus.
    const u = [fx.usage({ account: 'claude', meters: [fx.meter({ key: 'week', percent: 95, severity: 'critical' })] }), fx.usage({ account: 'claude2', meters: [fx.meter({ key: 'week', percent: 20 })] })];
    expect(resolveSuggestedAgent('claude:opus', accounts, [], u, fx.NOW)).toEqual({ account: 'claude2', model: 'opus' });
    // A routing group without a model resolves through pickFromGroup.
    const rGroup = route({
      action: 'start',
      actions: [['start', 1]],
      lanes: [{ id: '/api', p: 1 }],
      agents: [{ account: 'fast', model: null, p: 0.9 }],
    });
    expect(suggest(rGroup, b)[0]).toMatchObject({ kind: 'start', agent: 'fast' });
    const groups = [{ name: 'fast', strategy: 'usage' as const, members: [{ account: 'claude2', model: 'sonnet' }] }];
    expect(resolveSuggestedAgent('fast', accounts, groups, u, fx.NOW)).toEqual({ account: 'claude2', model: 'sonnet' });

    // Work that needs a service only some accounts reach starts on one of them: without an agent
    // pick, the one Auto picked of them; with one whose harness has none, the one of them with room.
    const needing = route({ action: 'start', actions: [['start', 1]], lanes: [{ id: '/api', p: 1 }], needs: { name: 'Gmail', accounts: ['claude2', 'codex'], p: 0.9 } });
    expect(suggest(needing, b)[0]).toMatchObject({ kind: 'start', agent: 'claude2', needs: { name: 'Gmail', accounts: ['claude2', 'codex'] } });
    expect(startAgentOf(needing)).toEqual({ agent: 'claude2', needs: { name: 'Gmail', accounts: ['claude2', 'codex'] } });
    expect(resolveSuggestedAgent('claude2', accounts, [], u, fx.NOW, [], ['claude2', 'codex'])).toEqual({ account: 'claude2', model: null });
    // The engine's pick by Auto's rules stands, its model too, though another of them has more room.
    const autoOnSonnet = route({ action: 'start', actions: [['start', 1]], lanes: [{ id: '/api', p: 1 }], needs: { name: 'Gmail', accounts: ['claude', 'claude2'], model: 'sonnet', p: 0.9 } });
    expect(suggest(autoOnSonnet, b)[0]).toMatchObject({ agent: 'claude:sonnet' });
    expect(resolveSuggestedAgent('claude:sonnet', accounts, [], u, fx.NOW, [], ['claude', 'claude2'])).toEqual({ account: 'claude', model: 'sonnet' });
    expect(resolveSuggestedAgent('claude:opus', accounts, [], u, fx.NOW, [], ['codex'])).toEqual({ account: 'codex', model: null });
    expect(resolveSuggestedAgent('fast', accounts, groups, u, fx.NOW, [], ['codex'])).toEqual({ account: 'codex', model: null });
    // Without it, a harness with room elsewhere is still found as before.
    expect(resolveSuggestedAgent('claude:opus', accounts, [], u, fx.NOW)).toEqual({ account: 'claude2', model: 'opus' });

    // With the picker on Claude app + high effort + newWorktree, Jev selecting Codex resolves a
    // start choice that drops Claude-only place, effort, and worktree capabilities.
    const pick = autoPick(accounts, [], fx.NOW);
    const opts = agentOptions(accounts, models, pick);
    const c = suggestedChoice('codex:gpt-5', accounts, models, efforts, [], pick, opts, 'claude', { agent: 'claude|', effort: 'high', place: 'claude-app', newWorktree: true });
    expect(c).toMatchObject({
      account: 'codex',
      placeNow: 'terminal',
      modelNow: 'gpt-5',
      startsOn: 'gpt-5',
      effortNow: null,
      effortWord: null,
      makesWorktree: false,
      inNewWorktree: false,
    });
  });

  it('uses per-project agent picks only for that project’s suggested starts', () => {
    const multiBoard = fx.board({
      lanes: [
        fx.lane({ id: '/acme/api', project: 'Acme', repo: 'api', callsign: 'api', reuse: 'free' }),
        fx.lane({ id: '/other/web', project: 'Other', repo: 'web', callsign: 'web', reuse: 'free' }),
      ],
    });
    const r = route({
      action: 'start',
      actions: [['start', 1]],
      lanes: [
        { id: '/acme/api', p: 0.7 },
        { id: '/other/web', p: 0.3 },
      ],
      repos: [
        { id: 'Acme/api', p: 0.7 },
        { id: 'Other/web', p: 0.3 },
      ],
      projectAgents: { Acme: [{ account: 'authorized', model: null, p: 0.92 }] },
    });
    const rows = suggest(r, multiBoard);
    expect(rows[0]).toMatchObject({ kind: 'start', lane: { project: 'Acme' }, agent: 'authorized' });
    expect(rows[1]).toMatchObject({ kind: 'start', lane: { project: 'Other' } });
    expect(rows[1].kind === 'start' ? rows[1].agent : null).toBeUndefined();

    // An empty projectAgents entry means that project picked `default`, overriding a global pick.
    const overrideDefault = route({
      action: 'start',
      actions: [['start', 1]],
      agents: [{ account: 'codex', model: null, p: 0.85 }],
      projectAgents: { Acme: [] },
    });
    expect(startAgentOf(overrideDefault, 'Acme')).toEqual({});
    expect(startAgentOf(overrideDefault, 'Other')).toEqual({ agent: 'codex' });
    expect(startAgentOf(overrideDefault)).toEqual({ agent: 'codex' });

    // In a scoped panel with a project-only rule, the repo row uses `projectAgents` while a
    // general chat row uses only the global `agents` choice (not the project rule).
    const withChat = fx.board({
      lanes: [
        fx.lane({ id: '/acme/api', project: 'Acme', repo: 'api', callsign: 'api', reuse: 'free' }),
        fx.lane({ id: '/chats', project: 'Elsewhere', repo: 'Chats', callsign: 'Chats', startsChats: true, hidden: true }),
      ],
    });
    const scopedChat = route({
      action: 'start',
      actions: [['start', 1]],
      lanes: [{ id: '/acme/api', p: 0.35 }],
      repos: [{ id: 'Acme/api', p: 0.35 }],
      noRepo: 0.65,
      agents: [{ account: 'personal', model: null, p: 0.8 }],
      projectAgents: { Acme: [{ account: 'authorized', model: null, p: 0.95 }] },
    });
    const scopedRows = suggest(scopedChat, withChat);
    expect(scopedRows[0]).toMatchObject({ kind: 'start', lane: { id: '/chats' }, agent: 'personal' });
    expect(scopedRows[1]).toMatchObject({ kind: 'start', lane: { id: '/acme/api' }, agent: 'authorized' });
  });

  it('keeps a harness/model pick inside the project’s Auto group instead of jumping to another account of that harness', () => {
    const work = fx.startAccount({ name: 'work', harness: 'claude', places: [ghostty], models, efforts });
    const personal = fx.startAccount({ name: 'personal', harness: 'claude', places: [ghostty], models, efforts });
    const codex = fx.startAccount({ name: 'codex', harness: 'codex', places: [ghostty], models: [{ id: 'gpt-5', label: 'GPT-5' }], efforts: [], worktree: false });
    const workGroup = { name: 'work-group', strategy: 'usage' as const, members: [{ account: 'work' }] };
    const personalGroup = { name: 'personal-group', strategy: 'usage' as const, members: [{ account: 'personal' }] };
    // personal has far more usage room than work, yet work:opus must stay in workGroup.
    const u = [
      fx.usage({ account: 'work', meters: [fx.meter({ key: 'week', percent: 70 })] }),
      fx.usage({ account: 'personal', meters: [fx.meter({ key: 'week', percent: 5 })] }),
    ];
    expect(resolveSuggestedAgent('work:opus', [work, personal, codex], [workGroup, personalGroup], u, fx.NOW, [], null, workGroup)).toEqual({ account: 'work', model: 'opus' });
    // An explicit cross-harness pick whose harness isn't in workGroup still resolves.
    expect(resolveSuggestedAgent('codex:gpt-5', [work, personal, codex], [workGroup, personalGroup], u, fx.NOW, [], null, workGroup)).toEqual({ account: 'codex', model: 'gpt-5' });
  });

  it('resolves checkout isolation per suggested repo rather than sharing the top repo’s', () => {
    const twoRepos = fx.board({
      lanes: [
        fx.lane({ id: '/acme/main', project: 'Acme', repo: 'api', callsign: 'api', origin: 'main', reuse: 'open', sessions: [fx.session({ key: 'c:acme-busy', status: 'working', live: true })] }),
        fx.lane({ id: '/acme/wt1', project: 'Acme', repo: 'api', callsign: 'wt1', origin: 'script', reuse: 'free' }),
        fx.lane({ id: '/other/main', project: 'Other', repo: 'web', callsign: 'web', origin: 'main', reuse: 'open', sessions: [fx.session({ key: 'c:busy', status: 'working', live: true })] }),
        fx.lane({ id: '/other/wt1', project: 'Other', repo: 'web', callsign: 'wt1', origin: 'script', reuse: 'free' }),
      ],
    });
    const r = route({
      action: 'start',
      actions: [['start', 1]],
      lanes: [
        { id: '/acme/main', p: 0.6 },
        { id: '/other/main', p: 0.4 },
      ],
      repos: [
        { id: 'Acme/api', p: 0.6 },
        { id: 'Other/web', p: 0.4 },
      ],
    });
    // Both main checkouts are busy and Acme's isolating agent lists both main paths, while Other's
    // terminal agent lists none: ignoring isolation would pick /acme/wt1, and sharing Acme's list
    // across repos would pick /other/main instead of /other/wt1.
    const rows = suggestions(r, twoRepos, (lane) => (lane.project === 'Acme' ? ['/acme/main', '/other/main'] : []));
    expect(rows[0]).toMatchObject({ kind: 'start', lane: { id: '/acme/main' } });
    expect(rows[1]).toMatchObject({ kind: 'start', lane: { id: '/other/wt1' } });
  });
});

describe('bot routing combination', () => {
  const bot = (id: string, slug: string, name: string, over: Record<string, unknown> = {}) => ({
    id,
    slug,
    name,
    emoji: '🤖',
    prompt: 'Coordinate.',
    folder: '/acme/api',
    account: 'claude',
    freshAfter: '',
    quiet: true,
    paused: false,
    may: { start: true, send: true, wake: false },
    createdAt: 1,
    updatedAt: 100,
    n: 1,
    notes: '',
    past: [],
    triggers: [],
    runs: [],
    waiting: 0,
    starting: false,
    asks: [],
    carried: [],
    attached: [],
    project: 'Acme',
    ...over,
  });

  const botSess = session('c:bot', 'idle', { bot: { id: 'b-coord', slug: 'coord', name: 'Coordinator', emoji: '🤖', n: 2, current: true } });
  const helperSess = session('c:helper', 'working', { title: 'Fix retry button', helper: { parent: 'c:bot', report: true, yours: false } });
  const plainSess = session('c:plain', 'idle', { title: 'Auth refactor' });
  const acmeLane = lane('/acme/api', [botSess, helperSess, plainSess], 'api', { project: 'Acme', reuse: 'free' });
  const blogLane = lane('/blog/site', [], 'site', { project: 'Blog', reuse: 'free' });
  const coordBot = bot('b-coord', 'coord', 'Coordinator', { session: 'c:bot', project: 'Acme' });
  const standInBot = bot('b-rel', 'release', 'Release captain', { session: undefined, project: 'Acme' });
  const blogBot = bot('b-blog', 'editor', 'Blog editor', { session: undefined, project: 'Blog' });
  const on = fx.board({ lanes: [acmeLane, blogLane], bots: [coordBot, standInBot, blogBot] });

  it('combines P(send)*P(session) + P(start)*P(bot) and P(start)*P(standalone), deduplicating bot sessions', () => {
    const r = route({
      action: 'start',
      actions: [['start', 0.8], ['send', 0.2]],
      sessions: [{ id: 'c:bot', p: 0.5 }, { id: 'c:plain', p: 0.1 }],
      noSession: 0.4,
      lanes: [{ id: '/acme/api', p: 0.9 }],
      repos: [{ id: 'Acme/api', p: 0.9 }],
      bots: [{ id: 'b-coord', p: 0.85 }, { id: 'b-rel', p: 0.05 }],
      standalone: 0.1,
    });
    const got = suggestions(r, on, [], [], () => true, { project: 'Acme' });
    // P(b-coord) = 0.2*0.5 + 0.8*0.85 = 0.78; P(own) = 0.8*0.1*0.9 = 0.072 (under RUNNER_UP).
    expect(got[0]).toMatchObject({ kind: 'bot', key: 'suggest-bot:b-coord', p: expect.closeTo(0.78) });
    // Bot's own session c:bot is deduplicated and not listed again as send:c:bot.
    expect(got.some((x) => x.key === 'send:c:bot')).toBe(false);
    // Logging uses bare bot:<id> and alt-click logs open.
    expect(routeChoice(got[0])).toEqual({ kind: 'send', target: 'bot:b-coord', p: expect.closeTo(0.78) });
    expect(routeDone(got[0], true)).toEqual({ kind: 'open', target: 'bot:b-coord' });
  });

  it('lets standalone start lead when Jev favors standalone over bots', () => {
    const r = route({
      action: 'start',
      actions: [['start', 0.9], ['send', 0.1]],
      sessions: [],
      noSession: 1,
      lanes: [{ id: '/acme/api', p: 0.9 }],
      repos: [{ id: 'Acme/api', p: 0.9 }],
      bots: [{ id: 'b-coord', p: 0.15 }],
      standalone: 0.85,
    });
    const got = suggestions(r, on, [], [], () => true, { project: 'Acme' });
    // P(own) = 0.9*0.85*0.9 = 0.6885 > P(b-coord) = 0.135.
    expect(got[0]).toMatchObject({ kind: 'start', key: 'start:/acme/api', p: expect.closeTo(0.6885) });
  });

  it('resolves stand-in bot:<id> helper hits and maps duplicate working helpers to their parent bot', () => {
    const r = route({
      action: 'send',
      actions: [['send', 0.8], ['start', 0.2]],
      sessions: [{ id: 'bot:b-rel', p: 0.85 }],
      noSession: 0.15,
      lanes: [{ id: '/acme/api', p: 0.9 }],
      repos: [{ id: 'Acme/api', p: 0.9 }],
      bots: [{ id: 'b-rel', p: 0.7 }],
      standalone: 0.3,
    });
    const got = suggestions(r, on, [], [], () => true, { project: 'Acme' });
    expect(got[0]).toMatchObject({ kind: 'bot', key: 'suggest-bot:b-rel', p: expect.closeTo(0.82) });

    // Duplicate pointing at a bot's active helper suggests the parent bot rather than poking the helper.
    const dupRoute = route({
      action: 'start',
      actions: [['start', 0.7], ['send', 0.3]],
      sessions: [],
      noSession: 1,
      lanes: [{ id: '/acme/api', p: 0.9 }],
      repos: [{ id: 'Acme/api', p: 0.9 }],
      bots: [{ id: 'b-coord', p: 0.1 }],
      standalone: 0.9,
      duplicate: { id: 'c:helper', p: 0.8 },
    });
    const dupGot = suggestions(dupRoute, on, [], [], () => true, { project: 'Acme' });
    expect(dupGot.some((x) => x.kind === 'bot' && x.key === 'suggest-bot:b-coord')).toBe(true);
    expect(dupGot.some((x) => x.key === 'send:c:helper')).toBe(false);
  });

  it('scopes bot-question promotion in All projects to the likeliest repo’s project while keeping watchers and cross-project defaults', () => {
    const r = route({
      action: 'start',
      actions: [['start', 0.9], ['send', 0.1]],
      sessions: [],
      noSession: 1,
      lanes: [{ id: '/acme/api', p: 0.9 }],
      repos: [{ id: 'Acme/api', p: 0.9 }],
      bots: [{ id: 'b-blog', p: 0.85 }, { id: 'b-coord', p: 0.1 }],
      standalone: 0.05,
    });
    const got = suggestions(r, on, [], [], () => true, { project: 'All projects' });
    // Blog's bot is NOT promoted from the bot question because the likeliest repo is in Acme,
    // and its filtered-out mass returns to standalone so Acme's start leads over a 10% Acme bot.
    expect(got.some((x) => x.key === 'suggest-bot:b-blog')).toBe(false);
    expect(got[0]).toMatchObject({ kind: 'start', key: 'start:/acme/api', p: expect.closeTo(0.9 * 0.9 * 0.9) });

    // A bot whose folder is in Infra but watches All projects (orchestrator) or is Acme's default_bot
    // IS still promoted in All projects when the likeliest repo is in Acme.
    const watchSess = session('c:watch', 'idle', {
      bot: { id: 'b-watch', slug: 'watch', name: 'Watcher', emoji: '👀', n: 1, current: true },
      orchestrator: { schedule: 's-watch', paused: false },
    });
    const infraLane = lane('/infra/ops', [watchSess], 'ops', { project: 'Infra', reuse: 'free' });
    const watchBot = bot('b-watch', 'watch', 'Watcher', { session: 'c:watch', project: 'Infra' });
    const crossDefault = bot('b-xdef', 'xdef', 'Infra Coord', { session: undefined, project: 'Infra' });
    const crossBoard = fx.board({
      projects: [{ name: 'Acme', lanes: 1, repos: [], defaultBot: 'b-xdef' }],
      lanes: [acmeLane, infraLane],
      bots: [watchBot, crossDefault, blogBot],
    });
    const watchGot = suggestions(
      route({ action: 'start', actions: [['start', 0.9], ['send', 0.1]], sessions: [], noSession: 1, lanes: [{ id: '/acme/api', p: 0.9 }], repos: [{ id: 'Acme/api', p: 0.9 }], bots: [{ id: 'b-watch', p: 0.85 }], standalone: 0.15 }),
      crossBoard,
      [],
      [],
      () => true,
      { project: 'All projects' },
    );
    expect(watchGot[0]).toMatchObject({ kind: 'bot', key: 'suggest-bot:b-watch' });

    const defGot = suggestions(
      route({ action: 'start', actions: [['start', 0.9], ['send', 0.1]], sessions: [], noSession: 1, lanes: [{ id: '/acme/api', p: 0.9 }], repos: [{ id: 'Acme/api', p: 0.9 }], bots: [{ id: 'b-xdef', p: 0.85 }], standalone: 0.15 }),
      crossBoard,
      [],
      [],
      () => true,
      { project: 'All projects' },
    );
    expect(defGot[0]).toMatchObject({ kind: 'bot', key: 'suggest-bot:b-xdef' });
  });
});

