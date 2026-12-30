import { describe, expect, it } from 'vitest';
import { STAGE_COLUMNS, stageOfColumn, type BoardColumn, type BoardDoc } from './boards/model';
import { botHeadsOf, botsListedRows, standIn } from './bots';
import { memberTest, subjectsOf } from './boards/rules';
import {
  ageListingChain,
  asleepPins,
  asleepPrPins,
  pinsListed,
  ageListingPr,
  ageListingSession,
  archivedIn,
  archivedListed,
  chainOf,
  currentProject,
  deviceCountsOf,
  facetChips,
  helperCounts,
  HELPERS_SHOWN_MAX,
  inPinOrder,
  addedSessions,
  archivedOn,
  boardPart,
  projectOfCard,
  laneInQuery,
  placeHelpers,
  revealing,
  toggleShown,
  sessionItemOf,
  showingHelper,
  sideCounts,
  prIn,
  prInDone,
  prInFilter,
  prInQuery,
  prCardItem,
  projectActions,
  projectsOf,
  prRowOf,
  prSessionsWith,
  prRowsOf,
  prsRead,
  recentSessionCount,
  runCounts,
  sessionIn,
  sessionIndexOf,
  sessionInFilter,
  sessionInQuery,
  sessionItemsOf,
  sessionTops,
  botTops,
  unlistedHelpers,
  botFamilyListed,
  hiddenUnderBot,
  withBotCounts,
  saidLinesOf,
  shownSessionsOf,
  todoInQuery,
  unarchived,
  agentOptions,
  facetsIn,
  facetsOn,
  onlyPick,
  prFacetOptions,
  prInFacets,
  sessionInFacets,
  sessionLabelOptions,
  todoInFacets,
  todoLabelOptions,
  togglePick,
  type Facets,
  scheduleAtWork,
  scheduleSessions,
  schedulesIn,
  harnessSchedulesIn,
  unreadIn,
} from './boardLists';
import { canvasLabelOptions, cardMatches, columnShown, kanbanColumns, kanbanOf, kanbanSessionCards } from './boardKanban';
import { entitiesOf } from './canvas/model';
import { needsOn } from './devices';
import { bayOf, isDone, runsShownKey, selfShownKey, sessionHomes, unattended } from './lanes';
import { ALL_PROJECTS } from './quick';
import { blankSchedule } from './schedules';
import { todoItem, type TodoItem } from './todos';
import * as fx from './testing/fixtures';
import { prSections } from './ui/PrsView';
import type { Board, HarnessSchedule, Label, Lane, Pr, PrItem, ProjectSummary, ScheduleItem, Session, SideGlance, TextHit, Todo } from './types';
import { doneApart, familiesOf, groupHeadRows, groupSessions, helpersUnder, sessionSections, type SessionItem } from './ui/SessionsView';
import { GROUP_SHOWN, groupsOf, type GroupOptions } from './groups';

const NOW = fx.NOW;
const DAY = 86_400_000;

const session = (key: string, over: Partial<Session> = {}): Session => fx.session({ key, ...over });
/** A worktree whose bay and glyph follow from its sessions and PR, as the engine's would. */
const lane = (id: string, sessions: Session[] = [], over: Partial<Lane> = {}): Lane => {
  const [bay, glyph] = bayOf(sessions, over.pr ?? null);
  return fx.lane({ id, sessions, bay, glyph, ...over });
};
const item = (l: Lane, s: Session): SessionItem => ({ kind: 'agent', key: `${l.id}::${s.key}`, lane: l, session: s });
const project = (name: string): ProjectSummary => ({ name, lanes: 1, repos: [] });

describe('projectsOf', () => {
  it('lists this device’s projects as they are when the other devices add none', () => {
    const here = [project('Acme'), project('Elsewhere')];
    expect(projectsOf(here, [lane('@b1:/r/app', [], { project: 'Acme' })])).toBe(here);
  });

  it('adds a project only another device has before Elsewhere, counting its worktrees, and skips hidden ones', () => {
    const there = [lane('@b1:/r/x', [], { project: 'Side' }), lane('@b1:/r/y', [], { project: 'Side' }), lane('@b1:/r/z', [], { project: 'Gone', hidden: true })];
    expect(projectsOf([project('Acme'), project('Elsewhere')], there).map((p) => [p.name, p.lanes])).toEqual([
      ['Acme', 1],
      ['Side', 2],
      ['Elsewhere', 1],
    ]);
    expect(projectsOf([project('Acme')], there).map((p) => p.name)).toEqual(['Acme', 'Side']);
  });
});

describe('currentProject', () => {
  const projects = [project('Elsewhere'), project('Acme'), project('Beta')];
  it('keeps the one picked while it’s listed, and All projects', () => {
    expect(currentProject('Beta', projects, false)).toBe('Beta');
    expect(currentProject(ALL_PROJECTS, projects, false)).toBe(ALL_PROJECTS);
  });
  it('falls back to the first project but Elsewhere, else all of them', () => {
    expect(currentProject('Gone', projects, false)).toBe('Acme');
    expect(currentProject(null, projects, false)).toBe('Acme');
    expect(currentProject('Gone', [project('Elsewhere')], false)).toBe(ALL_PROJECTS);
  });
  it('holds the one picked until the board is read', () => {
    expect(currentProject('Beta', [], true)).toBe('Beta');
    expect(currentProject(null, [], true)).toBe(ALL_PROJECTS);
  });
});

describe('searching', () => {
  const s = session('claude:work:s1', { title: 'Fix the login', account: 'work', excerpt: 'Pushed a branch' });
  const l = lane('/r/app/feature', [s], { branch: 'feat/login', pr: fx.pr({ number: 42, title: 'Login page' }), headline: 'waiting on CI' });

  it('finds a worktree by its name, branch, headline, path, PR and its sessions’ accounts and titles, in any case', () => {
    for (const q of ['', 'FEATURE', 'feat/log', 'waiting on', '/r/app', '#42', 'login page', 'work fix']) expect(laneInQuery(l, q)).toBe(true);
    expect(laneInQuery(l, 'nothing like it')).toBe(false);
  });

  it('finds a session by its title, account and excerpt, then its worktree and PR', () => {
    const r = item(l, s);
    for (const q of ['', 'fix the', 'WORK', 'pushed a', 'feature', 'feat/login', '#42 login']) expect(sessionInQuery(r, q)).toBe(true);
    // The headline is the worktree's, which the session's row doesn't show.
    expect(sessionInQuery(r, 'waiting on')).toBe(false);
  });

  it('finds a PR by its number with or without #, title, author, branch, repo and labels', () => {
    const labels = [{ name: 'needs-copy', color: 'fbca04' }, { name: 'dependencies', color: '0366d6', description: 'Pull requests that update a dependency file' }];
    const p = prRowOf(fx.prItem({ number: 42, title: 'Login page', author: 'sam', head: 'feat/login', repoSlug: 'acme/web', labels }), new Map(), sessionIndexOf([]));
    for (const q of ['', '42', '#42', 'LOGIN', 'sam', 'feat/', 'acme/web', 'page login', 'Dependencies', 'needs-copy login']) expect(prInQuery(p, q)).toBe(true);
    expect(prInQuery(p, 'docs')).toBe(false);
    // A label's description isn't searched: only what the row shows.
    expect(prInQuery(p, 'update')).toBe(false);
  });

  it('finds by every word in any order, as the quick panel does, a short one among others only whole', () => {
    const r = item(l, s);
    for (const q of ['login fix', 'branch pushed', 'work  login']) expect(sessionInQuery(r, q)).toBe(true);
    expect(laneInQuery(l, 'ci waiting')).toBe(true);
    // The "a" of "Pushed a branch" counts whole, so "fix a" finds it, but "fix g" isn't a word there.
    expect(sessionInQuery(r, 'fix a')).toBe(true);
    expect(sessionInQuery(r, 'fix g')).toBe(false);
    expect(sessionInQuery(r, 'login nothing')).toBe(false);
  });

  it('finds a todo by its title, description, labels and what it’s linked to', () => {
    const t = todoItem(fx.todo({ id: 't1', title: 'Ship the login', description: 'Before Friday', labels: ['l1'], worktrees: [l.id], sessions: [s.key] }), new Map([[l.id, l]]), new Map([[s.key, { lane: l, session: s }]]), new Map([['l1', { id: 'l1', name: 'Bug', color: 'red' }]]));
    for (const q of ['', 'bug', 'friday ship', 'feat/login', 'work fix']) expect(todoInQuery(t, q)).toBe(true);
    expect(todoInQuery(t, 'nothing like it')).toBe(false);
  });
});

describe('searching what was said', () => {
  const s = session('claude:work:s1', { title: 'Fix the login', account: 'work' });
  const quiet = session('claude:work:s2', { title: 'Tidy the docs', account: 'work' });
  const l = lane('/r/app/feature', [s, quiet], { pr: fx.pr({ number: 42, title: 'Login page' }) });
  const hit = (key: string, snippet: string, you = false): TextHit => ({ key, snippet, you, at: NOW, score: 4 });
  const said = new Map([[quiet.key, hit(quiet.key, 'The webhook retries twice, then gives up.')]]);

  it('finds a session, its worktree, its PR and its todo by what was said in it', () => {
    expect(sessionInQuery(item(l, quiet), 'webhook retries', said)).toBe(true);
    expect(sessionInQuery(item(l, s), 'webhook retries', said)).toBe(false);
    expect(laneInQuery(l, 'webhook retries', said)).toBe(true);
    expect(laneInQuery(lane('/r/other', [s]), 'webhook retries', said)).toBe(false);
    const pr = fx.prItem({ number: 42, title: 'Login page', lanes: [l.id], sessions: [{ lane: l.id, key: quiet.key }] });
    expect(prInQuery(prRowOf(pr, new Map([[l.id, l]]), sessionIndexOf([l])), 'webhook retries', said)).toBe(true);
    expect(prInQuery(prRowOf({ ...pr, sessions: [] }, new Map([[l.id, l]]), sessionIndexOf([l])), 'webhook retries', said)).toBe(false);
    const t = todoItem(fx.todo({ id: 't1', title: 'Ship it', sessions: [quiet.key] }), new Map([[l.id, l]]), new Map([[quiet.key, { lane: l, session: quiet }]]), new Map());
    expect(todoInQuery(t, 'webhook retries', said)).toBe(true);
    expect(shownSessionsOf([item(l, s), item(l, quiet)], 0, new Set(), 'webhook retries', [], said).map((r) => r.session.key)).toEqual([quiet.key]);
    expect(archivedIn([lane('/r/a', [{ ...quiet, archived: true }])], ALL_PROJECTS, 'webhook retries', said).map((r) => r.session.key)).toEqual([quiet.key]);
  });

  it('gives a line only to the sessions found by what was said and not by what describes them', () => {
    const lines = saidLinesOf([item(l, s), item(l, quiet)], 'webhook retries', said);
    expect([...lines.keys()]).toEqual([quiet.key]);
    expect(lines.get(quiet.key)).toEqual({ text: 'The webhook retries twice, then gives up.', you: false, marks: [[4, 11], [12, 19]] });
    // Both said "fix", but it's in s's title, so s's row needs no line to say why it's listed.
    const fix = new Map([
      [s.key, hit(s.key, 'You asked to fix it first.', true)],
      [quiet.key, hit(quiet.key, 'A fix for the docs.')],
    ]);
    expect([...saidLinesOf([item(l, s), item(l, quiet)], 'fix', fix).keys()]).toEqual([quiet.key]);
    expect(saidLinesOf([item(l, quiet)], '', said).size).toBe(0);
  });
});

describe('the status filters on a session', () => {
  const at = (status: Session['status'], pr: Pr | null = null) => {
    const s = session('claude:claude:a', { status });
    return item(lane('/r/a', [s], { pr }), s);
  };

  it('puts errors with what needs you, and takes Working and Your turn as they are', () => {
    expect(sessionIn(at('needs'), 'needs')).toBe(true);
    expect(sessionIn(at('error'), 'needs')).toBe(true);
    expect(sessionIn(at('working'), 'working')).toBe(true);
    expect(sessionIn(at('unread'), 'unread')).toBe(true);
    expect(sessionIn(at('idle'), 'working')).toBe(false);
    // An idle parent waiting on reporting helpers matches the Working filter through shownSessionsOf.
    const coord = item(lane('/r/a'), session('coord', { status: 'idle', lastActivity: NOW, waitingHelpers: { working: 1, waiting: 0, since: NOW - 60_000 } }));
    const plain = item(lane('/r/a'), session('plain', { status: 'idle', lastActivity: NOW }));
    expect(sessionIn(coord, 'working')).toBe(true);
    expect(shownSessionsOf([coord, plain], NOW - DAY, new Set(), '', ['working']).map((r) => r.session.key)).toEqual(['coord']);
  });

  it('goes by its worktree’s PR for In review and PR needs work, and by the bay otherwise', () => {
    expect(sessionIn(at('idle', fx.pr({ state: 'open' })), 'review')).toBe(true);
    expect(sessionIn(at('idle', fx.pr({ state: 'merged' })), 'review')).toBe(false);
    expect(sessionIn(at('idle', fx.pr({ state: 'closed' })), 'review')).toBe(false);
    expect(sessionIn(at('idle', fx.pr({ checks: fx.checks({ failed: 1 }) })), 'work')).toBe(true);
    expect(sessionIn(at('idle'), 'work')).toBe(false);
    expect(sessionIn(at('idle', fx.pr({ state: 'merged' })), 'merged')).toBe(true);
  });

  it('lets a session through when any filter takes it, and every session with none', () => {
    expect(sessionInFilter(at('working'), [])).toBe(true);
    expect(sessionInFilter(at('working'), ['needs', 'working'])).toBe(true);
    expect(sessionInFilter(at('working'), ['needs', 'unread'])).toBe(false);
  });
});

describe('the status filters on a PR', () => {
  const row = (statuses: [Session['status'], boolean][], over: Parameters<typeof fx.prItem>[0] = {}) => {
    const l = lane('/r/a');
    const sessions = statuses.map(([status, visitor], i) => ({ lane: l, session: session(`claude:claude:s${i}`, { status, visitor: visitor ? 'claude:claude:x' : null }) }));
    return { kind: 'pr' as const, key: 'pr:x', pr: fx.prItem(over), lane: null, sessions, places: [], primary: null };
  };

  it('goes by the sessions that worked on it, leaving out visitors from other worktrees', () => {
    expect(prIn(row([['working', false]]), 'working')).toBe(true);
    expect(prIn(row([['error', false]]), 'needs')).toBe(true);
    expect(prIn(row([['working', true]]), 'working')).toBe(false);
    expect(prIn(row([['unread', false]]), 'needs')).toBe(false);
  });

  it('leaves out archived sessions, listed on it as having worked on it', () => {
    const r = row([['unread', false]]);
    expect(prIn(r, 'unread')).toBe(true);
    expect(prIn({ ...r, sessions: r.sessions.map((x) => ({ ...x, session: { ...x.session, archived: true } })) }, 'unread')).toBe(false);
  });

  it('is in review while open, needs work with failing checks, and is in no bay of its own', () => {
    expect(prIn(row([]), 'review')).toBe(true);
    expect(prIn(row([], { state: 'merged' }), 'review')).toBe(false);
    expect(prIn(row([], { checks: fx.checks({ failed: 2 }) }), 'work')).toBe(true);
    expect(prIn(row([]), 'idle')).toBe(false);
    expect(prInFilter(row([]), [])).toBe(true);
    expect(prInFilter(row([]), ['idle', 'review'])).toBe(true);
  });
});

describe('the sidebar’s facets', () => {
  const agent = (account: string, n: number) => {
    const s = session(`${account}:${account}:s${n}`, { account });
    return item(lane(`/r/${n}`, [s]), s);
  };
  const pr = (repoSlug: string, number: number, labels: string[] = [], over: Parameters<typeof fx.prItem>[0] = {}) => prRowOf(fx.prItem({ repoSlug, number, labels: labels.map((name) => ({ name, color: 'ff0000' })), ...over }), new Map(), new Map());
  const todo = (id: string, labels: string[], over: Partial<Todo> = {}) => todoItem(fx.todo({ id, labels, ...over }), new Map(), new Map(), new Map());

  it('picks and unpicks, and a chip’s double-click shows only its pick, or everything again', () => {
    let f: Facets = {};
    f = togglePick(f, 'repos', 'o/a');
    f = togglePick(f, 'repos', 'o/b');
    expect(f.repos).toEqual(['o/a', 'o/b']);
    expect(togglePick(f, 'repos', 'o/a').repos).toEqual(['o/b']);
    expect(onlyPick(f, 'repos', 'o/b').repos).toEqual(['o/b']);
    expect(onlyPick({ repos: ['o/b'] }, 'repos', 'o/b').repos).toEqual([]);
  });

  it('offers each view its own, and counts as narrowing only the picks of the view showing', () => {
    expect(facetsIn('sessions')).toEqual(['agents', 'sessionLabels']);
    expect(facetsIn('prs')).toEqual(['repos', 'prLabels', 'authors']);
    expect(facetsIn('todo')).toEqual(['labels']);
    expect(facetsIn('kanban')).toEqual(['labels']);
    expect(facetsIn('canvas')).toEqual(['labels']);
    expect(facetsIn('worktrees')).toEqual([]);
    expect(facetsOn({ agents: ['codex'], repos: [], labels: ['l1'] }, 'sessions')).toEqual(['agents']);
    expect(facetsOn({ agents: ['codex'], repos: [] }, 'prs')).toEqual([]);
  });

  it('lets a row through with any of a facet’s picks, when every facet holds', () => {
    expect(sessionInFacets(agent('codex', 1), {})).toBe(true);
    expect(sessionInFacets(agent('codex', 1), { agents: ['claude', 'codex'] })).toBe(true);
    expect(sessionInFacets(agent('codex', 1), { agents: ['claude'] })).toBe(false);
    expect(prInFacets(pr('o/a', 1, ['bug']), { repos: ['o/a'], prLabels: ['bug', 'docs'] })).toBe(true);
    expect(prInFacets(pr('o/a', 1, ['bug']), { repos: ['o/a'], prLabels: ['docs'] })).toBe(false);
    expect(prInFacets(pr('o/a', 1), { repos: ['o/b'] })).toBe(false);
    expect(prInFacets(pr('o/a', 1, [], { author: 'ana' }), { authors: ['ana', 'bo'] })).toBe(true);
    expect(prInFacets(pr('o/a', 1, [], { author: 'ana' }), { authors: ['bo'] })).toBe(false);
    expect(prInFacets(pr('o/a', 1, [], { author: null }), { authors: ['bo'] })).toBe(false);
    expect(todoInFacets(todo('a', ['l1', 'l2']), { labels: ['l2'] })).toBe(true);
    expect(todoInFacets(todo('a', []), { labels: ['l2'] })).toBe(false);
  });

  it('narrows sessions to the labels you put on them, by name whatever its case', () => {
    const bug: Label = { id: 'l1', name: 'Bug', color: 'red' };
    const theirs: Label = { id: 'l-other-mac', name: 'bug', color: 'teal' };
    const release: Label = { id: 'l2', name: 'Release', color: 'blue' };
    const labelled = (account: string, n: number, labels: Label[]) => {
      const s = session(`${account}:${account}:s${n}`, { account, labels });
      return item(lane(`/r/${n}`, [s]), s);
    };
    const rows = [labelled('codex', 1, [bug, release]), labelled('claude', 2, [theirs]), labelled('codex', 3, []), labelled('claude', 4, [release])];
    expect(rows.filter((r) => sessionInFacets(r, { sessionLabels: ['bug'] })).map((r) => r.session.key)).toEqual(['codex:codex:s1', 'claude:claude:s2']);
    expect(rows.filter((r) => sessionInFacets(r, { agents: ['claude'], sessionLabels: ['release'] })).map((r) => r.session.key)).toEqual(['claude:claude:s4']);
    // One option for a name another Mac's sessions wear too, as the first wears it.
    expect(sessionLabelOptions(rows, {}).map((o) => [o.id, o.label, o.color, o.count])).toEqual([
      ['bug', 'Bug', 'red', 2],
      ['release', 'Release', 'blue', 2],
    ]);
    // Agents picked narrow the labels' counts, and labels picked the agents'.
    expect(sessionLabelOptions(rows, { agents: ['codex'] }).map((o) => [o.id, o.count])).toEqual([
      ['bug', 1],
      ['release', 1],
    ]);
    expect(agentOptions(rows, { sessionLabels: ['release'] }).map((o) => [o.id, o.count])).toEqual([
      ['claude', 1],
      ['codex', 1],
    ]);
    expect(sessionInQuery(rows[0], 'releas')).toBe(true);
  });

  it('counts the Kanban’s sessions in its labels, so one only sessions wear is there to pick', () => {
    const labels: Label[] = [
      { id: 'l-bug', name: 'Bug', color: 'red' },
      { id: 'l-spike', name: 'Spike', color: 'blue' },
    ];
    const s = session('claude:claude:k', { labels: [{ id: 'l-their-bug', name: 'BUG', color: 'teal' }, labels[1]] });
    const sessions = [item(lane('/r/k', [s]), s)];
    expect(todoLabelOptions([todo('a', ['l-bug'])], labels, {}).map((o) => [o.id, o.count])).toEqual([['l-bug', 1]]);
    expect(todoLabelOptions([todo('a', ['l-bug'])], labels, {}, sessions).map((o) => [o.id, o.count])).toEqual([
      ['l-bug', 2],
      ['l-spike', 1],
    ]);
  });

  it('counts each option, the most first, keeping one picked that has none left', () => {
    const rows = [agent('codex', 1), agent('claude', 2), agent('codex', 3)];
    expect(agentOptions(rows, { agents: ['cursor'] }).map((o) => [o.id, o.count])).toEqual([
      ['codex', 2],
      ['claude', 1],
      ['cursor', 0],
    ]);
  });

  it('counts a PR facet’s open PRs as the other facet narrows them, naming repos as GitHub does', () => {
    const rows = [pr('o/app', 1, ['bug']), pr('o/app', 2), pr('o/web', 3, ['bug', 'docs']), pr('o/web', 4, ['bug'], { state: 'merged' })];
    const all = prFacetOptions(rows, {});
    expect(all.repos.map((o) => [o.id, o.label, o.count])).toEqual([
      ['o/app', 'app', 2],
      ['o/web', 'web', 1],
    ]);
    expect(all.prLabels.map((o) => [o.id, o.count, o.color])).toEqual([
      ['bug', 2, 'ff0000'],
      ['docs', 1, 'ff0000'],
    ]);
    // A repo picked narrows the labels' counts, not its own.
    const picked = prFacetOptions(rows, { repos: ['o/web'] });
    expect(picked.repos.map((o) => o.count)).toEqual([2, 1]);
    expect(picked.prLabels.map((o) => [o.id, o.count])).toEqual([
      ['bug', 1],
      ['docs', 1],
    ]);
  });

  it('counts open PRs by who opened them, yours first as Me', () => {
    const rows = [
      pr('o/app', 1, ['bug'], { author: 'ana' }),
      pr('o/app', 2, [], { author: 'ana' }),
      pr('o/web', 3, [], { author: 'me', mine: true }),
      pr('o/web', 4, [], { author: 'bo', state: 'merged' }),
      pr('o/web', 5, [], { author: null }),
    ];
    expect(prFacetOptions(rows, {}).authors.map((o) => [o.id, o.label, o.count])).toEqual([
      ['me', 'Me', 1],
      ['ana', 'ana', 2],
    ]);
    // The other facets narrow its counts, and a pick with none left stays to unpick.
    expect(prFacetOptions(rows, { prLabels: ['bug'], authors: ['bo'] }).authors.map((o) => [o.id, o.count])).toEqual([
      ['ana', 1],
      ['bo', 0],
    ]);
    // Picked, it narrows the others' counts.
    expect(prFacetOptions(rows, { authors: ['me'] }).repos.map((o) => [o.id, o.count])).toEqual([['o/web', 1]]);
    // Under Mine, only yours count, and you're still Me.
    const yours = prFacetOptions(rows, {}, (r) => r.pr.mine);
    expect(yours.authors.map((o) => [o.id, o.label, o.count])).toEqual([['me', 'Me', 1]]);
    expect(yours.repos.map((o) => [o.id, o.count])).toEqual([['o/web', 1]]);
  });

  it('lists todos’ labels in your order, counting the ones not done', () => {
    const labels = [
      { id: 'l1', name: 'billing', color: 'red' as const },
      { id: 'l2', name: 'docs', color: 'teal' as const },
      { id: 'l3', name: 'unused', color: 'gray' as const },
    ];
    const rows = [todo('a', ['l2']), todo('b', ['l1', 'l2']), todo('c', ['l1'], { status: 'done' })];
    expect(todoLabelOptions(rows, labels, {}).map((o) => [o.id, o.label, o.count])).toEqual([
      ['l1', 'billing', 1],
      ['l2', 'docs', 2],
    ]);
    expect(todoLabelOptions(rows, labels, { labels: ['l3'] }).map((o) => o.id)).toEqual(['l1', 'l2', 'l3']);
    // One picked and since deleted can still be unpicked.
    expect(todoLabelOptions(rows, labels, { labels: ['gone'] }).map((o) => [o.id, o.label])).toEqual([
      ['l1', 'billing'],
      ['l2', 'docs'],
      ['gone', 'Deleted label'],
    ]);
  });
});

describe('the Sessions view’s lists', () => {
  const old = session('claude:claude:old', { lastActivity: NOW - 5 * DAY });
  const live = session('claude:claude:live', { lastActivity: NOW - 60_000, status: 'working' });
  const gone = session('claude:claude:gone', { archived: true, lastActivity: NOW - 2 * DAY });
  const gone2 = session('claude:claude:gone2', { archived: true, lastActivity: NOW - DAY });
  const visiting = session('claude:claude:v', { visitor: 'claude:claude:live' });
  const a = lane('/r/a', [old, live, gone, visiting]);
  const b = lane('/r/b', [gone2], { project: 'Other' });

  it('leaves archived sessions out of every worktree, and a worktree without any as it was', () => {
    const plain = lane('/r/c', [live]);
    const [x, y] = unarchived([a, plain]);
    expect(x.sessions.map((s) => s.key)).toEqual(['claude:claude:old', 'claude:claude:live', 'claude:claude:v']);
    expect(y).toBe(plain);
  });

  it('gives back the same copy of a worktree that is the same object, so its row can skip rendering, and a new one for a worktree that changed', () => {
    const [first] = unarchived([a]);
    expect(unarchived([a])[0]).toBe(first);
    const changed = { ...a, sessions: [...a.sessions, session('claude:claude:new')] };
    const [next] = unarchived([changed]);
    expect(next).not.toBe(first);
    expect(next.sessions.map((s) => s.key)).toEqual(['claude:claude:old', 'claude:claude:live', 'claude:claude:v', 'claude:claude:new']);
  });

  it('lists the project’s archived sessions, the latest first, without visitors', () => {
    expect(archivedIn([a, b], 'Acme').map((r) => r.key)).toEqual(['/r/a::claude:claude:gone']);
    expect(archivedIn([a, b], ALL_PROJECTS).map((r) => r.key)).toEqual(['/r/b::claude:claude:gone2', '/r/a::claude:claude:gone']);
  });

  it('splits the Done sessions from the Archived ones, keeping their order', () => {
    const now = new Date(2026, 9, 14, 12).getTime();
    const at = (key: string, t: number, done?: Session['done']): SessionItem => ({ kind: 'agent', key, lane: lane('/r/a'), session: session(key, { archived: true, lastActivity: t, done }) });
    const kept = (at: number, over: Partial<NonNullable<Session['done']>> = {}) => ({ at, until: at + 3 * DAY, ...over });
    const rows = [
      // Marked done an hour ago: Done for its three days.
      at('today', now - 3_600_000, kept(now - 3_600_000)),
      // Its days up, but its worktree is kept while its pull request is open: still Done.
      at('held', now - 5 * DAY, kept(now - 5 * DAY, { waits: true, held: 'its pull request is open' })),
      // Archived an hour ago, with nothing kept: Archived at once, however recent.
      at('archived', now - 3_600_000),
      // Its days up and its worktree gone: Archived.
      at('swept', now - 4 * DAY, kept(now - 4 * DAY)),
    ];
    const { done, archived } = doneApart(rows, now);
    expect([done.map((r) => r.key), archived.map((r) => r.key)]).toEqual([
      ['today', 'held'],
      ['archived', 'swept'],
    ]);
    // Only an archived session is Done: one taken out of the archive isn't, whatever it kept.
    expect(isDone({ archived: false, done: kept(now) }, now)).toBe(false);
    // Open, Done & Archived lists them all, the Done first, which its keys and picks go by too;
    // shut, a search lists the Done it finds, and no search none.
    const interleaved = [rows[2], rows[0], rows[3], rows[1]];
    expect(archivedListed(interleaved, true, false, now).map((r) => r.key)).toEqual(['today', 'held', 'archived', 'swept']);
    expect(archivedListed(rows, true, true, now).map((r) => r.key)).toEqual(['today', 'held', 'archived', 'swept']);
    expect(archivedListed(rows, false, true, now).map((r) => r.key)).toEqual(['today', 'held']);
    expect(archivedListed(rows, false, false, now)).toEqual([]);
  });

  it('lists the archived sessions a search finds, as Sessions searches the rest', () => {
    const named = { ...gone, title: 'Fix the login flake' };
    const lanes = [lane('/r/a', [old, named]), b];
    expect(archivedIn(lanes, ALL_PROJECTS, 'LOGIN').map((r) => r.key)).toEqual(['/r/a::claude:claude:gone']);
    expect(archivedIn(lanes, ALL_PROJECTS, 'checkout')).toEqual([]);
    expect(archivedIn(lanes, ALL_PROJECTS, '').map((r) => r.key)).toEqual(['/r/b::claude:claude:gone2', '/r/a::claude:claude:gone']);
  });

  it('has each session once in the worktree it runs in, keyed by both', () => {
    expect(sessionItemsOf([lane('/r/a', [old, visiting])]).map((r) => r.key)).toEqual(['/r/a::claude:claude:old']);
  });

  it('shows sessions active since the cutoff and pinned ones, then the search and the filters', () => {
    const items = sessionItemsOf([lane('/r/a', [old, live])]);
    const cutoff = NOW - DAY;
    expect(shownSessionsOf(items, cutoff, new Set(), '', []).map((r) => r.session.key)).toEqual(['claude:claude:live']);
    expect(shownSessionsOf(items, cutoff, new Set(['claude:claude:old']), '', []).map((r) => r.session.key)).toEqual(['claude:claude:old', 'claude:claude:live']);
    expect(shownSessionsOf(items, 0, new Set(), '', ['working']).map((r) => r.session.key)).toEqual(['claude:claude:live']);
    expect(shownSessionsOf(items, 0, new Set(), 'nothing', [])).toEqual([]);
    expect(recentSessionCount(items, cutoff, new Set())).toBe(1);
    expect(recentSessionCount(items, 0, new Set())).toBe(2);
  });

  it('puts the pinned rows in the pins’ order, leaving out pins not shown', () => {
    const rows = [{ k: 'a' }, { k: 'b' }, { k: 'c' }];
    expect(inPinOrder(rows, ['c', 'x', 'a'], (r) => r.k)).toEqual([{ k: 'c' }, { k: 'a' }]);
  });

  describe('helpers', () => {
    const NONE_SHOWN: ReadonlySet<string> = new Set();
    const boss = session('claude:claude:boss', { status: 'idle' });
    const helper = (key: string, status: Session['status'], helps: Session['helper'] = { parent: boss.key }) => session(key, { status, helper: helps });
    const busy = helper('codex:codex:busy', 'working');
    const done = helper('codex:codex:done', 'idle');
    const asks = helper('codex:codex:asks', 'needs');
    const review = helper('claude:claude:review', 'idle', { pr: 'acme/app#7' });
    const reviewAsks = helper('claude:claude:review2', 'error', { pr: 'acme/app#7' });
    const keysOf = (rows: { session: Session }[]) => rows.map((r) => r.session.key);

    it('lists a helper with the session it works for while it works or waits on you, and counts the rest there', () => {
      const items = sessionItemsOf([lane('/r/a', [boss, busy, done, asks])]);
      expect(keysOf(placeHelpers(items, false))).toEqual([boss.key, busy.key, asks.key]);
      const c = helperCounts(items).get(boss.key);
      expect(c).toMatchObject({ count: 3, working: 1, waiting: 1 });
      // Each for its chip, the most urgent first, as a lane lists its sessions.
      expect(c?.each.map((g) => [g.key, g.status])).toEqual([
        [asks.key, 'needs'],
        [busy.key, 'working'],
        [done.key, 'idle'],
      ]);
      // A review says which PR.
      const reviewOfMine = helper('claude:claude:rv', 'idle', { parent: boss.key, pr: 'acme/app#204' });
      expect(helperCounts(sessionItemsOf([lane('/r/a', [boss, reviewOfMine])])).get(boss.key)?.each[0].review).toBe('#204');
    });

    // Asked 2026-12-08: a snoozed helper took room under its session as one at work does.
    it('puts a snoozed helper away under its session as a finished one is, until you ask for them all', () => {
      const later = NOW + 86_400_000;
      const sleepyBusy = { ...busy, snoozedUntil: later };
      const sleepyDone = { ...done, snoozedUntil: later };
      const sleepyAsks = { ...asks, snoozedUntil: later };
      const items = sessionItemsOf([lane('/r/a', [boss, sleepyBusy, sleepyDone, sleepyAsks])]);
      // One at work stays, snoozed or not; one asking you doesn't till its time.
      expect(keysOf(placeHelpers(items, false))).toEqual([boss.key, busy.key]);
      // All of them where you asked, and every one a search finds.
      expect(keysOf(placeHelpers(items, false, new Set([boss.key])))).toEqual([boss.key, busy.key, done.key, asks.key]);
      expect(keysOf(placeHelpers(items, true))).toEqual(keysOf(items));
      // Its session not listed, it isn't listed on its own either, as it would be asking you.
      expect(keysOf(placeHelpers(sessionItemsOf([lane('/r/a', [sleepyAsks])]), false))).toEqual([]);
      expect(keysOf(placeHelpers(sessionItemsOf([lane('/r/a', [asks])]), false))).toEqual([asks.key]);
      // A helper you're talking to is a session of yours, listed as one, snoozed or not.
      const yours = { ...sleepyAsks, helper: { parent: boss.key, yours: true } };
      expect(keysOf(placeHelpers(sessionItemsOf([lane('/r/a', [yours])]), false))).toEqual([asks.key]);
      // Its chip: it doesn't wait on you, it's after the one at work, and its glance says until
      // when it's snoozed.
      const c = helperCounts(items).get(boss.key);
      expect(c).toMatchObject({ count: 3, working: 1, waiting: 0 });
      expect(c?.each.map((g) => g.key)).toEqual([busy.key, asks.key, done.key]);
      expect(c?.each.find((g) => g.key === asks.key)?.snoozedUntil).toBe(later);
      // A finished one comes before it, as Idle does before Snoozed on the headings.
      const awakeDone = sessionItemsOf([lane('/r/a', [boss, sleepyAsks, done, busy])]);
      expect(helperCounts(awakeDone).get(boss.key)?.each.map((g) => g.key)).toEqual([busy.key, done.key, asks.key]);
      // Shown from its card, its session's helpers are all listed, as for a finished one.
      const row = (s: Session) => items.find((r) => r.session.key === s.key)!;
      expect(showingHelper(['x'], placeHelpers(items, false), row(sleepyAsks))).toEqual(['x', boss.key]);
    });

    // From the review of #673: a pinned helper vanished once snoozed, from Pinned and its chip.
    it('keeps a helper you pinned listed when it’s snoozed, for Pinned to put away behind its chip', () => {
      const later = NOW + 86_400_000;
      const sleepyAsks = { ...asks, snoozedUntil: later };
      const sleepyTurn = { ...helper('codex:codex:turn', 'unread'), snoozedUntil: later };
      const items = sessionItemsOf([lane('/r/a', [boss, sleepyAsks, sleepyTurn])]);
      const pinned = new Set([asks.key, sleepyTurn.key]);
      const listed = placeHelpers(items, false, NONE_SHOWN, items, pinned);
      expect(keysOf(listed)).toEqual([boss.key, asks.key, sleepyTurn.key]);
      // Not pinned, they're put away under the session as before.
      expect(keysOf(placeHelpers(items, false, NONE_SHOWN, items))).toEqual([boss.key]);
      // Pinned puts them away itself, its chip counting them, and lists them once it's opened.
      const tops = sessionTops(listed, { keys: [...pinned], set: pinned }, 'apart');
      expect([...tops.asleep].sort()).toEqual([...pinned].sort());
      expect(keysOf(pinsListed(tops.pinned, tops.asleep, false, (r) => r.session.key))).toEqual([]);
      expect(keysOf(pinsListed(tops.pinned, tops.asleep, true, (r) => r.session.key))).toEqual([asks.key, sleepyTurn.key]);
    });

    it('lists every helper of a session you asked to see them all of, finished ones too', () => {
      const items = sessionItemsOf([lane('/r/a', [boss, busy, done, asks])]);
      expect(keysOf(placeHelpers(items, false, new Set([boss.key])))).toEqual([boss.key, busy.key, done.key, asks.key]);
      // Not where the session itself isn't listed.
      expect(keysOf(placeHelpers(sessionItemsOf([lane('/r/a', [done])]), false, new Set([boss.key])))).toEqual([]);
      // One the age or status filter left out, which its chip counts, comes from all of them.
      const filtered = sessionItemsOf([lane('/r/a', [boss, busy])]);
      const all = sessionItemsOf([lane('/r/a', [boss, busy, done, asks])]);
      expect(keysOf(placeHelpers(filtered, false, new Set([boss.key]), all)).sort()).toEqual([boss.key, busy.key, done.key, asks.key].sort());
      expect(keysOf(placeHelpers(filtered, false, new Set(), all))).toEqual([boss.key, busy.key]);
      // The chip's double-click turns it on and off, keeping the latest.
      expect(toggleShown(['a'], 'b')).toEqual(['a', 'b']);
      expect(toggleShown(['a', 'b'], 'a')).toEqual(['b']);
      const full = Array.from({ length: HELPERS_SHOWN_MAX }, (_, i) => `s${i}`);
      expect(toggleShown(full, 'new')).toEqual([...full.slice(1), 'new']);
    });

    it('says on its chip’s card who runs each and where, if not in its session’s worktree', () => {
      const reports = helper('codex:codex:reports', 'working', { parent: boss.key, report: true });
      const away = { ...done, model: 'gpt-5.5', account: 'codex' };
      const items = sessionItemsOf([lane('/r/a', [boss, reports]), lane('/r/b', [away], { callsign: 'elsewhere' })]);
      const [a, b] = helperCounts(items).get(boss.key)?.each ?? [];
      expect([a.key, a.worktree, a.reports, a.model]).toEqual([reports.key, null, true, null]);
      expect([b.key, b.worktree, b.reports, b.model, b.account]).toEqual([away.key, 'elsewhere', false, 'gpt-5.5', 'codex']);
      expect(a.excerpt).toBe(reports.excerpt);
    });

    it('lists a helper its card shows under its session, unless it’s listed there anyway', () => {
      const items = sessionItemsOf([lane('/r/a', [boss, busy, done, asks])]);
      const row = (s: Session) => items.find((r) => r.session.key === s.key)!;
      const listed = placeHelpers(items, false);
      expect(showingHelper(['x'], listed, row(done))).toEqual(['x', boss.key]);
      // Listed, at work or waiting on you, or its session's helpers all listed: as it was.
      const shown = ['x'];
      expect(showingHelper(shown, listed, row(busy))).toBe(shown);
      expect(showingHelper(shown, listed, row(asks))).toBe(shown);
      const all = [boss.key];
      expect(showingHelper(all, listed, row(done))).toBe(all);
      // A search that finds a finished one lists it, but opening one Codealong runs clears the
      // search, which would leave it out: its session is added all the same.
      const searched = placeHelpers(items, true);
      expect(keysOf(searched)).toContain(done.key);
      expect(keysOf(placeHelpers(items, false, new Set(showingHelper([], searched, row(done)))))).toContain(done.key);
      // A search that finds only its session leaves an active one out, which its card still
      // shows: a click lists it, the search still there.
      for (const status of ['working', 'needs', 'error', 'unread'] as const) {
        const parent = { ...boss, title: 'Implement feature' };
        const kid = { ...helper('codex:codex:kid', status), title: 'Review changes' };
        const both = sessionItemsOf([lane('/r/a', [parent, kid])]);
        const found = placeHelpers(shownSessionsOf(both, 0, new Set(), 'Implement feature', []), true, new Set(), both);
        expect(keysOf(found)).toEqual([parent.key]);
        const after = showingHelper([], found, both[1]);
        expect(keysOf(placeHelpers(shownSessionsOf(both, 0, new Set(), 'Implement feature', []), true, new Set(after), both))).toEqual([parent.key, kid.key]);
      }
      // A row of its own made as the list makes them.
      expect(sessionItemOf({ lane: row(done).lane, session: done })).toEqual(row(done));
    });

    it('lists a helper’s own helpers under it in turn, and all of them when it’s asked to', () => {
      const kid = helper('codex:codex:kid', 'working');
      const grandkid = (status: Session['status']) => helper('claude:claude:grandkid', status, { parent: kid.key });
      expect(keysOf(placeHelpers(sessionItemsOf([lane('/r/a', [boss, kid, grandkid('working')])]), false))).toEqual([boss.key, kid.key, 'claude:claude:grandkid']);
      const items = sessionItemsOf([lane('/r/a', [boss, kid, grandkid('idle')])]);
      expect(keysOf(placeHelpers(items, false))).toEqual([boss.key, kid.key]);
      expect(keysOf(placeHelpers(items, false, new Set([kid.key])))).toEqual([boss.key, kid.key, 'claude:claude:grandkid']);
      // Not under a helper that isn't listed itself.
      expect(keysOf(placeHelpers(sessionItemsOf([lane('/r/a', [boss, { ...kid, status: 'idle' }, grandkid('idle')])]), false, new Set([kid.key])))).toEqual([boss.key]);
      // Three-level chain: an idle helper waiting on its working reporting child stays listed so
      // its working child stays visible underneath it.
      const waitingMid = { ...kid, status: 'idle' as const, waitingHelpers: { working: 1, waiting: 0, since: NOW - 60_000 } };
      const deep = sessionItemsOf([lane('/r/a', [boss, waitingMid, grandkid('working')])]);
      expect(keysOf(placeHelpers(deep, false))).toEqual([boss.key, kid.key, 'claude:claude:grandkid']);
    });

    it('puts a pinned session’s helpers under it among the pinned ones', () => {
      const rows = placeHelpers(sessionItemsOf([lane('/r/a', [boss, busy, asks, session('claude:claude:other')])]), false);
      const under = helpersUnder(rows, new Set([boss.key]));
      expect([...under.keys()]).toEqual([boss.key]);
      expect(under.get(boss.key)?.map((r) => [r.session.key, r.nested])).toEqual([
        [asks.key, true],
        [busy.key, true],
      ]);
      expect(helpersUnder(rows, new Set(['claude:claude:other'])).size).toBe(0);
      // Pinned too, a helper is listed once, as a pinned one, not under its session as well.
      expect(helpersUnder(rows, new Set([boss.key, asks.key])).get(boss.key)?.map((r) => r.session.key)).toEqual([busy.key]);
      // A pinned helper's own helpers go under it.
      const kid = helper('codex:codex:kid', 'working');
      const grandkid = helper('claude:claude:grandkid', 'working', { parent: kid.key });
      const family = placeHelpers(sessionItemsOf([lane('/r/a', [boss, kid, grandkid])]), false);
      expect(helpersUnder(family, new Set([kid.key])).get(kid.key)?.map((r) => r.session.key)).toEqual([grandkid.key]);
      expect(helpersUnder(family, new Set([kid.key])).has(boss.key)).toBe(false);
      // Session and helper both pinned: the helper's helper under it, and nothing twice.
      const both = helpersUnder(family, new Set([boss.key, kid.key]));
      expect([...both].map(([k, rs]) => [k, rs.map((r) => r.session.key)])).toEqual([[kid.key, [grandkid.key]]]);
    });

    it('leads with the sessions hearing a meeting, pinned or not, then the pinned ones, each with its helpers', () => {
      const meeting = session('claude:claude:meeting', { status: 'idle', listening: true, lastActivity: NOW - 1000 });
      const call = session('claude:claude:call', { status: 'working', listening: true, lastActivity: NOW });
      const todo = helper('codex:codex:todo', 'working', { parent: meeting.key });
      const other = session('claude:claude:other');
      const rows = placeHelpers(sessionItemsOf([lane('/r/a', [boss, busy, meeting, todo, call, other])]), false);
      const pins = (keys: string[]) => ({ keys, set: new Set(keys) });
      const tops = sessionTops(rows, pins([meeting.key, boss.key]), 'apart');
      // Hearing, in the list's order, the pinned one with them rather than among the pins.
      expect(keysOf(tops.listening)).toEqual([call.key, meeting.key]);
      expect(keysOf(tops.pinned)).toEqual([boss.key]);
      expect([...tops.under].map(([k, rs]) => [k, keysOf(rs)])).toEqual([
        [boss.key, [busy.key]],
        [meeting.key, [todo.key]],
      ]);
      expect(keysOf(tops.rest)).toEqual([other.key]);
      // Once it stops, it's back in its place among the pins.
      const quiet = rows.map((r) => (r.session.listening ? { ...r, session: { ...r.session, listening: undefined } } : r));
      const after = sessionTops(quiet, pins([meeting.key, boss.key]), 'apart');
      expect(keysOf(after.listening)).toEqual([]);
      expect(keysOf(after.pinned)).toEqual([meeting.key, boss.key]);
      expect(keysOf(after.rest)).toEqual([call.key, other.key]);
      // Nothing hearing and nothing pinned: all of it is the rest.
      expect(sessionTops(quiet, pins([]), 'apart').rest).toEqual(quiet);
    });

    // Asked 2026-12-08: a snoozed pin took the room of one at work in Pinned.
    it('tucks a snoozed pin away behind Pinned’s chip, unless it works or what’s under it waits on you', () => {
      const later = NOW + 86_400_000;
      const sleepy = session('claude:claude:sleepy', { status: 'idle', snoozedUntil: later });
      const turning = session('claude:claude:turning', { status: 'working', snoozedUntil: later });
      const awake = session('claude:claude:awake', { status: 'idle' });
      const snoozedBoss = { ...boss, snoozedUntil: later };
      const pins = (keys: string[]) => ({ keys, set: new Set(keys) });
      const order = [sleepy.key, turning.key, boss.key, awake.key];
      // The boss's helper asks you: the boss stays in sight with it.
      const asking = placeHelpers(sessionItemsOf([lane('/r/a', [snoozedBoss, asks, sleepy, turning, awake])]), false);
      const tops = sessionTops(asking, pins(order), 'apart');
      expect([...tops.asleep]).toEqual([sleepy.key]);
      expect(keysOf(pinsListed(tops.pinned, tops.asleep, false, (r) => r.session.key))).toEqual([turning.key, boss.key, awake.key]);
      // Opened, each is in its place among the pins.
      expect(keysOf(pinsListed(tops.pinned, tops.asleep, true, (r) => r.session.key))).toEqual(order);
      // Its helper at work and asking nothing: the boss sleeps with it.
      const quiet = placeHelpers(sessionItemsOf([lane('/r/a', [snoozedBoss, busy, sleepy, turning, awake])]), false);
      const after = sessionTops(quiet, pins(order), 'apart');
      expect([...after.asleep].sort()).toEqual([boss.key, sleepy.key].sort());
      expect(asleepPins(after.pinned, new Map())).toEqual(after.asleep);
      // None asleep: the same pins, as they were.
      expect(keysOf(pinsListed(after.pinned, new Set(), false, (r) => r.session.key))).toEqual(order);
    });

    it('tucks a pinned PR away while its review or merge is snoozed', () => {
      const row = (number: number, over: Parameters<typeof fx.prItem>[0]) => prRowOf(fx.prItem({ number, key: `acme/web#${number}`, ...over }), new Map(), sessionIndexOf([]));
      const later = NOW + 86_400_000;
      const review = row(1, { reviewRequested: true, snoozedUntil: later });
      const merge = row(2, { mine: true, snoozedUntil: later });
      const open = row(3, { reviewRequested: true });
      const merged = row(4, { reviewRequested: true, snoozedUntil: later, state: 'merged' });
      expect([...asleepPrPins([review, merge, open, merged])]).toEqual([review.pr.key, merge.pr.key]);
    });

    it('leaves a helper out while it doesn’t need you when its session isn’t listed, and a review always, unless a search finds it', () => {
      const items = sessionItemsOf([lane('/r/a', [busy, done, asks, review, reviewAsks])]);
      expect(keysOf(placeHelpers(items, false))).toEqual([asks.key, reviewAsks.key]);
      expect(keysOf(placeHelpers(items, true))).toEqual(keysOf(items));
      // Nothing to place: the same list back.
      const plain = sessionItemsOf([lane('/r/a', [boss])]);
      expect(placeHelpers(plain, false)).toBe(plain);
      // Archived helpers aren't counted.
      expect(helperCounts(sessionItemsOf([lane('/r/a', [boss, { ...done, archived: true }])])).size).toBe(0);
    });

    it('lists a finished review a window asks to show on its own, no session above it to list it under', () => {
      const items = sessionItemsOf([lane('/r/a', [boss, done, review])]);
      const row = (s: Session) => items.find((r) => r.session.key === s.key)!;
      const shown = revealing(['x'], items, row(review));
      expect(shown).toEqual(['x', selfShownKey(review.key)]);
      expect(keysOf(placeHelpers(items, false, new Set(shown)))).toEqual([boss.key, review.key]);
      // Its key lists only it: not a helper of a session with that key.
      expect(keysOf(placeHelpers(items, false, new Set([selfShownKey(boss.key)])))).toEqual([boss.key]);
      // A finished helper of a session is still listed with every helper of its session.
      expect(revealing([], items, row(done))).toEqual([boss.key]);
      // One whose session is archived, so not on the board: on its own too.
      const orphaned = helper('codex:codex:orphaned', 'idle', { parent: 'claude:claude:archived' });
      const alone = sessionItemsOf([lane('/r/a', [boss, orphaned])]);
      const theirs = revealing([], alone, alone.find((r) => r.session.key === orphaned.key)!);
      expect(theirs).toEqual([selfShownKey(orphaned.key)]);
      expect(keysOf(placeHelpers(alone, false, new Set(theirs)))).toEqual([boss.key, orphaned.key]);
    });

    it('lists a helper or a review you’re talking to as a session of yours, still counted on its session’s chip', () => {
      const talking = (s: Session): Session => ({ ...s, helper: { ...s.helper, yours: true } });
      const items = sessionItemsOf([lane('/r/a', [talking(done), talking(review), busy])]);
      expect(keysOf(placeHelpers(items, false))).toEqual([done.key, review.key]);
      expect(unattended(talking(done))).toBe(false);
      expect(helperCounts(sessionItemsOf([lane('/r/a', [boss, talking(done)])])).get(boss.key)?.count).toBe(1);
    });
  });

  describe('what goes under a bot’s session', () => {
    const head = item(lane('/r/bot'), session('bot', { status: 'idle', bot: { id: 'b-1', slug: 's', name: 'S', n: 1, current: true } }));
    const keysOf = (rows: { session: Session }[]) => rows.map((r) => r.session.key);
    const underOf = (t: { under: Map<string, SessionItem[]> }) => [...t.under].map(([k, rs]) => [k, keysOf(rs)]);
    // A helper of the bot's that asks you, with its own at work and a session it started; one at
    // work, and a helper of that one's that hit an error; a session the bot started that asks you,
    // and one of yours.
    const asks = session('asks', { status: 'needs', helper: { parent: 'bot', report: true } });
    const itsOwn = session('its-own', { status: 'working', helper: { parent: 'asks', report: true } });
    const itsStarted = session('its-started', { status: 'unread', origin: { key: 'asks', how: 'started' } });
    const busy = session('busy', { status: 'working', helper: { parent: 'bot', report: true } });
    const busyFailed = session('busy-failed', { status: 'error', helper: { parent: 'busy', report: true } });
    const started = session('started', { status: 'needs', origin: { key: 'bot', how: 'started' } });
    const yours = session('yours', { status: 'idle' });
    // As Sessions lists them, its bot's own session left out for its row in Bots (useBoardLists.ts):
    // what asks you, under what's listed, or on its own; the helper at work nowhere.
    const items = sessionItemsOf([lane('/r/a', [asks, itsOwn, itsStarted, busy, busyFailed, started, yours])]);
    const rest = placeHelpers(items, false, new Set(), [...items, head]);
    const unlisted = unlistedHelpers(items, new Set(keysOf(rest)), new Set());

    it('takes its helpers, whatever they wait on, and what’s listed under them, with Started sessions apart', () => {
      expect(keysOf(rest)).toEqual(['asks', 'its-own', 'its-started', 'busy-failed', 'started', 'yours']);
      expect(keysOf(unlisted)).toEqual(['busy']);
      const bots = botTops([head], rest, unlisted, 'apart');
      expect(underOf(bots)).toEqual([['bot', ['asks', 'its-own', 'busy', 'busy-failed']]]);
      expect(keysOf(bots.rest)).toEqual(['its-started', 'started', 'yours']);
      // An idle bot helper waiting on its own working reporting child stays in unlistedHelpers too.
      const mid = session('mid', { status: 'idle', helper: { parent: 'bot', report: true }, waitingHelpers: { working: 1, waiting: 0, since: NOW - 60_000 } });
      const leaf = session('leaf', { status: 'working', helper: { parent: 'mid', report: true } });
      const nestedItems = sessionItemsOf([lane('/r/a', [mid, leaf])]);
      const nestedRest = placeHelpers(nestedItems, false, new Set(), [...nestedItems, head]);
      const nestedUnlisted = unlistedHelpers(nestedItems, new Set(keysOf(nestedRest)), new Set());
      expect(keysOf(nestedUnlisted)).toEqual(['mid', 'leaf']);
      expect(underOf(botTops([head], nestedRest, nestedUnlisted, 'apart'))).toEqual([['bot', ['mid', 'leaf']]]);
    });

    // Asked 2026-12-08: snoozed helpers are put away under a session, but a bot's are its own to show.
    it('still takes a snoozed helper of its own that asks you, which Sessions puts away elsewhere', () => {
      const snoozed = sessionItemsOf([lane('/r/a', [{ ...asks, snoozedUntil: NOW + 3_600_000 }, itsOwn, busy])]);
      const snoozedRest = placeHelpers(snoozed, false, new Set(), [...snoozed, head]);
      expect(keysOf(snoozedRest)).toEqual([]);
      const snoozedUnlisted = unlistedHelpers(snoozed, new Set(keysOf(snoozedRest)), new Set());
      // Snoozed, it's after the one at work, as the headings put the snoozed last, with its own under it.
      const under = botTops([head], snoozedRest, snoozedUnlisted, 'apart').under.get('bot') ?? [];
      expect(under.map((r) => [r.session.key, r.depth])).toEqual([
        ['busy', 1],
        ['asks', 1],
        ['its-own', 2],
      ]);
    });

    it('takes the sessions it started too, whatever they wait on, with Started sessions under theirs', () => {
      const bots = botTops([head], rest, unlisted, 'under');
      expect(underOf(bots)).toEqual([['bot', ['asks', 'its-started', 'its-own', 'started', 'busy', 'busy-failed']]]);
      expect(keysOf(bots.rest)).toEqual(['yours']);
    });

    // Asked 2026-12-10: a bot's helpers at work took the room of what wants you.
    it('lists its helpers only while they want you, keeping one with something under it that does', () => {
      const family = (place: 'apart' | 'under') => botTops([head], rest, unlisted, place).under.get('bot') ?? [];
      const listed = (shown: Set<string>, place: 'apart' | 'under' = 'apart', found: Set<string> | null = null) => keysOf(botFamilyListed('bot', family(place), shown, place, found));
      // The helper of the one asking you goes to the chip; the one at work stays for the error under it.
      expect(listed(new Set())).toEqual(['asks', 'busy', 'busy-failed']);
      // Where you asked to see all of a session's helpers, its ones at work are listed too.
      expect(listed(new Set(['asks']))).toEqual(['asks', 'its-own', 'busy', 'busy-failed']);
      expect(listed(new Set([selfShownKey('its-own')]))).toEqual(['asks', 'its-own', 'busy', 'busy-failed']);
      // The sessions it started stay, whatever they wait on.
      expect(listed(new Set(), 'under')).toEqual(['asks', 'its-started', 'started', 'busy', 'busy-failed']);
    });

    it('lists, while a search is on, only the helpers it found and what they’re listed under', () => {
      const family = botTops([head], rest, unlisted, 'apart').under.get('bot') ?? [];
      const listed = (found: string[], shown = new Set<string>()) => keysOf(botFamilyListed('bot', family, shown, 'apart', new Set(found)));
      // A search that finds none of them lists none, the one asking you too.
      expect(listed([])).toEqual([]);
      // One it found deep in the tree comes with the ones it's listed under.
      expect(listed(['its-own'])).toEqual(['asks', 'its-own']);
      expect(listed(['busy-failed'])).toEqual(['busy', 'busy-failed']);
      // What you asked to see stays listed all the same: the bot's own helpers, not theirs.
      expect(listed([], new Set(['bot']))).toEqual(['asks', 'busy']);
    });

    // Asked 2026-12-17: a helper you replied to went to work, and left its row and the panel.
    it('keeps the helper the panel shows listed while it works, till another is picked', () => {
      const family = botTops([head], rest, unlisted, 'apart').under.get('bot') ?? [];
      const listed = (held: string | null, found: Set<string> | null = null) => keysOf(botFamilyListed('bot', family, new Set(), 'apart', found, held));
      // A helper at work, of one that asks you, stays under it while it's the one you see.
      expect(listed('its-own')).toEqual(['asks', 'its-own', 'busy', 'busy-failed']);
      expect(listed(null)).toEqual(['asks', 'busy', 'busy-failed']);
      // The bot's own, the one you just replied to.
      const replied = item(lane('/r/a'), session('replied', { status: 'working', helper: { parent: 'bot', report: true } }));
      expect(keysOf(botFamilyListed('bot', [replied], new Set(), 'apart', null, 'replied'))).toEqual(['replied']);
      expect(keysOf(botFamilyListed('bot', [replied], new Set(), 'apart', null, 'asks'))).toEqual([]);
      // While a search is on, only what it found, as nowhere else in Sessions.
      expect(listed('its-own', new Set())).toEqual([]);
    });

    it('says which of its helpers its rows leave out, so showing one lists it', () => {
      const all = [...items, head];
      const of = (s: Session) => all.find((r) => r.session.key === s.key)!;
      expect(hiddenUnderBot(of(busy), all, new Set())).toBe(true);
      // A helper of one of its helpers too, and not one that wants you, or one you asked to see.
      expect(hiddenUnderBot(of(itsOwn), all, new Set())).toBe(true);
      expect(hiddenUnderBot(of(asks), all, new Set())).toBe(false);
      expect(hiddenUnderBot(of(busy), all, new Set(['bot']))).toBe(false);
      expect(hiddenUnderBot(of(itsOwn), all, new Set([selfShownKey(itsOwn.key)]))).toBe(false);
      // Nor a session it started, nor a helper of one of yours.
      expect(hiddenUnderBot(of(itsStarted), all, new Set())).toBe(false);
      const boss = item(lane('/r/a'), session('boss', { status: 'idle' }));
      const kid = item(lane('/r/a'), session('kid', { status: 'working', helper: { parent: 'boss', report: true } }));
      expect(hiddenUnderBot(kid, [boss, kid], new Set())).toBe(false);
      // Shown from the quick panel, a helper at work under the bot lists its bot's helpers, which
      // `placeHelpers` alone would call listed already.
      expect(revealing([], all, of(busy))).toEqual(['bot']);
      expect(revealing([], all, of(asks))).toEqual([]);
    });

    it('counts a bot’s family’s helpers from every project, the rest from the view’s', () => {
      const own = new Map([['bot', 1], ['other', 2]]);
      const everywhere = new Map([['bot', 3], ['other', 5], ['busy', 4]]);
      expect([...withBotCounts(own, everywhere, ['bot', 'busy'])]).toEqual([['bot', 3], ['other', 2], ['busy', 4]]);
      expect(withBotCounts(own, everywhere, [])).toEqual(own);
    });

    it('leaves a session it started its own helpers at work, as any session of yours has them', () => {
      const mine = session('mine', { status: 'working', origin: { key: 'bot', how: 'started' } });
      const kid = session('kid', { status: 'working', helper: { parent: 'mine', report: true } });
      const worker = session('worker', { status: 'working', helper: { parent: 'bot', report: true } });
      const family = [mine, kid, worker].map((s) => item(lane('/r/a'), s));
      expect(keysOf(botFamilyListed('bot', family, new Set(), 'under'))).toEqual(['mine', 'kid']);
    });

    it('leaves forks, other sessions’ and sessions that name each other where they are, and all of it with no bot', () => {
      const of = (s: Session) => item(lane('/r/a'), s);
      const others = [session('fork', { origin: { key: 'bot', how: 'fork' } }), session('other', { origin: { key: 'someone', how: 'started' } }), session('x', { origin: { key: 'y', how: 'started' } }), session('y', { origin: { key: 'x', how: 'started' } })].map(of);
      expect(underOf(botTops([head], others, [], 'under'))).toEqual([]);
      expect(botTops([head], others, [], 'under').rest).toEqual(others);
      expect(botTops([], rest, unlisted, 'under')).toEqual({ under: new Map(), rest });
    });

    it('lists a run of the bot’s under it only while it needs you, or where you asked to see its runs', () => {
      const run = (key: string, status: Session['status']) => session(key, { status, headless: true, origin: { key: 'bot', how: 'started' } });
      const runs = sessionItemsOf([lane('/r/a', [run('run', 'idle'), run('run-asks', 'needs')])]);
      // The bot's session is on the board, though not among the rest: its runs aren't ones no
      // session started, which are listed on their own.
      const listed = placeHelpers(runs, false, new Set(), [...runs, head]);
      expect(keysOf(listed)).toEqual(['run-asks']);
      const under = (shown: Set<string>) => underOf(botTops([head], listed, unlistedHelpers(runs, new Set(keysOf(listed)), shown), 'apart'));
      expect(under(new Set())).toEqual([['bot', ['run-asks']]]);
      expect(under(new Set([runsShownKey('bot')]))).toEqual([['bot', ['run-asks', 'run']]]);
      // Asking for all its helpers isn't asking for its runs.
      expect(under(new Set(['bot']))).toEqual([['bot', ['run-asks']]]);
    });

    it('lists a working helper attached to a stand-in bot (no live session yet) under that bot in the default active view', () => {
      const botLane = lane('/r/a', []);
      const bItem = {
        id: 'b-rel',
        slug: 'release',
        name: 'Release captain',
        prompt: 'Ship.',
        folder: '/r/a',
        worktree: '/r/a',
        account: 'claude',
        freshAfter: '',
        quiet: true,
        paused: false,
        may: { send: true, start: true, wake: false },
        createdAt: 0,
        updatedAt: 0,
        n: 0,
        waiting: 0,
        triggers: [],
        past: [],
        runs: [],
        notes: '/n.md',
        attached: ['working-h'],
      };
      const standInRow = item(botLane, standIn(bItem, botLane, NOW));
      expect(standInRow.session.bot?.current).toBe(false);
      const heads = botHeadsOf([standInRow]);
      expect(keysOf(heads)).toEqual(['bot:b-rel']);

      const working = session('working-h', { status: 'working', live: true, helper: { parent: 'bot:b-rel', report: true, yours: false } });
      const plain = session('plain', { status: 'idle' });
      const rows = sessionItemsOf([lane('/r/a', [working, plain])]);
      const restRows = placeHelpers(rows, false, new Set(), [...rows, ...heads]);
      expect(keysOf(restRows)).toEqual(['plain']);
      const unlistedRows = unlistedHelpers(rows, new Set(keysOf(restRows)), new Set());
      const parts = botTops(heads, restRows, unlistedRows, 'apart');
      expect(underOf(parts)).toEqual([['bot:b-rel', ['working-h']]]);
      // In the default 'active' view, the stand-in bot becomes listed because its helper is working.
      const listedBots = botsListedRows([standInRow], (k) => parts.under.get(k), 'active');
      expect(keysOf(listedBots)).toEqual(['bot:b-rel']);
    });

    it('leaves a helper Sessions lists nowhere to the session among the rest it works for, as Sessions lists that one', () => {
      // One the filters leave out, of a session the bot started: not under the bot either way.
      const filtered = item(lane('/r/a'), session('filtered', { status: 'working', helper: { parent: 'started', report: true } }));
      expect(underOf(botTops([head], rest, [...unlisted, filtered], 'under'))).toEqual(underOf(botTops([head], rest, unlisted, 'under')));
      expect(underOf(botTops([head], rest, [...unlisted, filtered], 'apart'))).toEqual(underOf(botTops([head], rest, unlisted, 'apart')));
    });
  });

  describe('headless runs', () => {
    const boss = session('claude:claude2:boss', { status: 'working' });
    const run = (key: string, status: Session['status'], over: Partial<Session> = {}) => session(key, { status, headless: true, origin: { key: boss.key, how: 'started' }, account: 'claude2', model: 'claude-opus-5-5', ...over });
    const busy = run('claude:claude2:busy', 'working');
    const busy2 = run('claude:claude2:busy2', 'working');
    const ended = run('claude:claude2:ended', 'idle');
    const asks = run('claude:claude2:asks', 'needs');
    const keysOf = (rows: { session: Session }[]) => rows.map((r) => r.session.key);

    it('counts the runs a session started on its row rather than listing them, at work or done', () => {
      const items = sessionItemsOf([lane('/r/a', [boss, busy, busy2, ended])]);
      expect(keysOf(placeHelpers(items, false))).toEqual([boss.key]);
      const c = runCounts(items).get(boss.key);
      expect(c).toMatchObject({ count: 3, working: 2, waiting: 0 });
      // Each for its chip's card, the ones at work first, saying who runs it on which model.
      expect(c?.each.map((g) => [g.key, g.status, g.account, g.model])).toEqual([
        [busy.key, 'working', 'claude2', 'claude-opus-5-5'],
        [busy2.key, 'working', 'claude2', 'claude-opus-5-5'],
        [ended.key, 'idle', 'claude2', 'claude-opus-5-5'],
      ]);
      // Not on its helpers' chip, and not the archived ones.
      expect(helperCounts(items).size).toBe(0);
      expect(runCounts(sessionItemsOf([lane('/r/a', [boss, { ...ended, archived: true }])])).size).toBe(0);
    });

    it('lists one that waits on you, all of them where you asked, under it, and the ones a search finds', () => {
      const items = sessionItemsOf([lane('/r/a', [boss, busy, ended, asks])]);
      expect(keysOf(placeHelpers(items, false))).toEqual([boss.key, asks.key]);
      // Listing its helpers doesn't list its runs; asking for its runs does.
      expect(keysOf(placeHelpers(items, false, new Set([boss.key])))).toEqual([boss.key, asks.key]);
      const all = placeHelpers(items, false, new Set([runsShownKey(boss.key)]));
      expect(keysOf(all)).toEqual([boss.key, busy.key, ended.key, asks.key]);
      expect(keysOf(placeHelpers(items, true))).toEqual(keysOf(items));
      // Listed, they go under it.
      const rows = sessionSections(all, 'status').flatMap((s) => s.rows);
      expect(rows.map((r) => [r.session.key, !!r.nested])).toEqual([
        [boss.key, false],
        [asks.key, true],
        [busy.key, true],
        [ended.key, true],
      ]);
    });

    it('lists a run its chip’s card shows under its session, its runs’ key added', () => {
      const items = sessionItemsOf([lane('/r/a', [boss, busy, ended, asks])]);
      const row = (s: Session) => items.find((r) => r.session.key === s.key)!;
      const listed = placeHelpers(items, false);
      expect(showingHelper(['x'], listed, row(ended))).toEqual(['x', runsShownKey(boss.key)]);
      expect(showingHelper(['x'], listed, row(busy))).toEqual(['x', runsShownKey(boss.key)]);
      // One that waits on you is listed anyway; and with its runs listed, nothing to add.
      const shown = ['x'];
      expect(showingHelper(shown, listed, row(asks))).toBe(shown);
      const all = [runsShownKey(boss.key)];
      expect(showingHelper(all, listed, row(ended))).toBe(all);
    });

    it('keeps what lists a run’s helper when its card lists the run, however many are kept', () => {
      const helper = session('codex:codex:helper', { status: 'idle', helper: { parent: boss.key } });
      const deep = run('claude:claude2:deep', 'idle', { origin: { key: helper.key, how: 'started' } });
      const items = sessionItemsOf([lane('/r/a', [boss, helper, deep])]);
      const row = (s: Session) => items.find((r) => r.session.key === s.key)!;
      // Its helper listed (every helper of the session shown), the oldest of a full list.
      const others = Array.from({ length: HELPERS_SHOWN_MAX - 1 }, (_, i) => `other${i}`);
      const shown = [boss.key, ...others];
      const listed = placeHelpers(items, false, new Set(shown));
      expect(keysOf(listed)).toEqual([boss.key, helper.key]);
      const next = showingHelper(shown, listed, row(deep), items);
      expect(next).toHaveLength(HELPERS_SHOWN_MAX);
      expect(next.slice(-2)).toEqual([boss.key, runsShownKey(helper.key)]);
      expect(keysOf(placeHelpers(items, false, new Set(next)))).toEqual([boss.key, helper.key, deep.key]);
    });

    it('lists a run or a finished helper a window asks to show, once the search clears', () => {
      const done = session('codex:codex:done', { status: 'idle', helper: { parent: boss.key } });
      const items = sessionItemsOf([lane('/r/a', [boss, busy, ended, asks, done])]);
      const row = (s: Session) => items.find((r) => r.session.key === s.key)!;
      // Its session's runs listed, not its helpers; and its helpers, not its runs.
      expect(revealing(['x'], items, row(busy))).toEqual(['x', runsShownKey(boss.key)]);
      expect(revealing([], items, row(done))).toEqual([boss.key]);
      expect(keysOf(placeHelpers(items, false, new Set(revealing([], items, row(ended)))))).toContain(ended.key);
      // Listed anyway: as it was.
      const shown = ['x'];
      expect(revealing(shown, items, row(asks))).toBe(shown);
      expect(revealing(shown, items, row(boss))).toBe(shown);
      const all = [runsShownKey(boss.key)];
      expect(revealing(all, items, row(busy))).toBe(all);
    });

    it('lists a run a window asks to show when its session is older than the age filter', () => {
      const ages = [
        { id: '1d', ms: DAY },
        { id: '3d', ms: 3 * DAY },
        { id: 'all', ms: 0 },
      ] as const;
      const old = { ...boss, lastActivity: NOW - 2 * DAY };
      const recent = { ...ended, lastActivity: NOW - 60_000 };
      const items = sessionItemsOf([lane('/r/a', [old, recent])]);
      const row = items.find((r) => r.session.key === recent.key)!;
      const chain = chainOf(row, items).map((r) => r.session.key);
      expect(chain).toEqual([recent.key, old.key]);
      // The run alone is let through already: its session needs the filter wider.
      expect(ageListingSession(recent, new Set(), ages, '1d', NOW)).toBeNull();
      const wider = ageListingChain(chainOf(row, items).map((r) => r.session), new Set(), ages, '1d', NOW);
      expect(wider).toBe('3d');
      const shown = new Set(revealing([], items, row));
      expect(keysOf(placeHelpers(shownSessionsOf(items, NOW - 3 * DAY, new Set(), '', []), false, shown, items))).toContain(recent.key);
      expect(ageListingChain([recent, old], new Set(), ages, '3d', NOW)).toBeNull();
    });

    it('climbs to the session that started one only when Sessions lists it there', () => {
      const kid = session('claude:claude2:kid', { status: 'idle', origin: { key: boss.key, how: 'started' } });
      const items = sessionItemsOf([lane('/r/a', [boss]), lane('/r/b', [kid])]);
      const row = items.find((r) => r.session.key === kid.key)!;
      expect(chainOf(row, items).map((r) => r.session.key)).toEqual([kid.key]);
      expect(chainOf(row, items, true).map((r) => r.session.key)).toEqual([kid.key, boss.key]);
    });

    it('lists a run of a finished helper a window asks to show, with the helper', () => {
      const helper = session('codex:codex:helper', { status: 'idle', helper: { parent: boss.key } });
      const run2 = run('claude:claude2:deep', 'idle', { origin: { key: helper.key, how: 'started' } });
      const items = sessionItemsOf([lane('/r/a', [boss, helper, run2])]);
      const row = items.find((r) => r.session.key === run2.key)!;
      expect(keysOf(placeHelpers(items, false))).toEqual([boss.key]);
      const shown = revealing([], items, row);
      expect(shown).toEqual([runsShownKey(helper.key), boss.key]);
      expect(keysOf(placeHelpers(items, false, new Set(shown)))).toEqual([boss.key, helper.key, run2.key]);
      // With as many kept as there can be, the ones it needs stay, its runs' among them, and the
      // oldest others go.
      const others = Array.from({ length: HELPERS_SHOWN_MAX - 1 }, (_, i) => `other${i}`);
      const full = revealing([runsShownKey(helper.key), ...others], items, row);
      expect(full).toHaveLength(HELPERS_SHOWN_MAX);
      expect(full.slice(-2)).toEqual([runsShownKey(helper.key), boss.key]);
      expect(full[0]).toBe('other1');
      expect(keysOf(placeHelpers(items, false, new Set(full)))).toEqual([boss.key, helper.key, run2.key]);
    });

    it('lists a run no session on the board started as a session of its own', () => {
      const lone = run('claude:claude2:lone', 'working', { origin: undefined });
      const gone = run('claude:claude2:gone', 'idle', { origin: { key: 'claude:claude2:closed', how: 'started' } });
      const items = sessionItemsOf([lane('/r/a', [boss, lone, gone])]);
      expect(keysOf(placeHelpers(items, false))).toEqual([boss.key, lone.key, gone.key]);
      expect(runCounts(items).get(boss.key)).toBeUndefined();
    });
  });
});

describe('Sessions grouped', () => {
  const at = (key: string, status: Session['status'], ago: number) => session(key, { status, lastActivity: NOW - ago, lastPromptAt: NOW - ago });
  const rowsOf = (lanes: Lane[]) => sessionItemsOf(lanes);
  const opts = (over: Partial<GroupOptions<SessionItem>> = {}): GroupOptions<SessionItem> => ({ opened: new Set(), whole: false, ...over });
  const a = lane('/r/a', [at('claude:claude:a1', 'idle', 60_000), at('claude:claude:a2', 'needs', 120_000)], { callsign: 'a' });
  const b = lane('/r/b', [at('claude:claude:b1', 'working', 30_000), at('claude:claude:b2', 'idle', 180_000)], { callsign: 'b' });
  const c = lane('/r/c', [at('claude:claude:c1', 'needs', 240_000)], { callsign: 'c' });
  const sections = sessionSections(rowsOf([a, b, c]), 'status');

  it('lists each worktree alphabetically with status ordering underneath each group', () => {
    const g = groupSessions(sections, 'worktree', opts());
    expect(g.groups.map((x) => [x.key, x.rows.map((r) => r.session.key)])).toEqual([
      ['/r/a', ['claude:claude:a2', 'claude:claude:a1']],
      ['/r/b', ['claude:claude:b1', 'claude:claude:b2']],
      ['/r/c', ['claude:claude:c1']],
    ]);
    // Each worktree's heading is a row, before its sessions, as the keyboard goes.
    expect(groupsOf(g).flatMap(groupHeadRows).map((r) => r.key)).toEqual(['/r/a', '/r/a::claude:claude:a2', '/r/a::claude:claude:a1', '/r/b', '/r/b::claude:claude:b1', '/r/b::claude:claude:b2', '/r/c', '/r/c::claude:claude:c1']);
  });

  it('orders groups by custom order first, then alphabetically for remaining groups', () => {
    const g = groupSessions(sections, 'worktree', opts({ order: ['/r/c', '/r/gone'] }));
    expect(g.groups.map((x) => x.key)).toEqual(['/r/c', '/r/a', '/r/b']);
  });

  it('folds a group’s sessions after the first few, but never the ones that wait on you or work', () => {
    const many = lane('/r/many', Array.from({ length: GROUP_SHOWN + 2 }, (_, i) => at(`claude:claude:m${i}`, 'idle', (i + 1) * 60_000)));
    const secs = sessionSections(rowsOf([many]), 'status');
    const [folded] = groupSessions(secs, 'worktree', opts()).groups;
    expect([folded.rows.length, folded.folded, folded.opened]).toEqual([GROUP_SHOWN, 2, false]);
    const [opened] = groupSessions(secs, 'worktree', opts({ opened: new Set(['worktree//r/many']) })).groups;
    expect([opened.rows.length, opened.folded, opened.opened]).toEqual([GROUP_SHOWN + 2, 0, true]);
    // A search lists them all, with nothing to fold again.
    const [found] = groupSessions(secs, 'worktree', opts({ whole: true })).groups;
    expect([found.rows.length, found.folded, found.opened]).toEqual([GROUP_SHOWN + 2, 0, false]);
    const busy = lane('/r/busy', Array.from({ length: GROUP_SHOWN + 1 }, (_, i) => at(`claude:claude:w${i}`, 'working', (i + 1) * 60_000)).concat(at('claude:claude:idle', 'idle', DAY / 2)));
    const [kept] = groupSessions(sessionSections(rowsOf([busy]), 'status'), 'worktree', opts()).groups;
    expect([kept.rows.length, kept.folded]).toEqual([GROUP_SHOWN + 1, 1]);
    // By start, one that needs you can come after five idle ones: it stays, where it falls.
    const started = (key: string, status: Session['status'], ago: number) => ({ ...at(key, status, 60_000), startedAt: NOW - ago });
    const late = lane('/r/late', [...Array.from({ length: GROUP_SHOWN + 1 }, (_, i) => started(`claude:claude:n${i}`, 'idle', (i + 1) * 60_000)), started('claude:claude:asks', 'needs', DAY / 2)]);
    // Grouped, the list is one run in Sort's order, as the window has it (useBoardLists.ts).
    const [byStart] = groupSessions(sessionSections(rowsOf([late]), 'started', 'apart', undefined, true), 'worktree', opts()).groups;
    expect(byStart.rows.map((r) => r.session.key).slice(GROUP_SHOWN)).toEqual(['claude:claude:asks']);
    expect(byStart.folded).toBe(1);
  });

  it('groups by repo alphabetically, with no heading among the rows', () => {
    const web = lane('/r/web', [at('claude:claude:w', 'idle', 60_000)], { repo: 'web', repoSlug: 'acme/web' });
    const web2 = lane('/r/web-2', [at('claude:claude:w2', 'needs', 120_000)], { repo: 'web', repoSlug: 'acme/web' });
    const local = lane('/r/local', [at('claude:claude:l', 'idle', 180_000)], { repo: 'scratch', repoSlug: null });
    const g = groupSessions(sessionSections(rowsOf([web, web2, local]), 'status'), 'repo', opts());
    expect(g.groups.map((x) => [x.key, x.rows.map((r) => r.session.key)])).toEqual([
      ['Acme/scratch', ['claude:claude:l']],
      ['acme/web', ['claude:claude:w2', 'claude:claude:w']],
    ]);
    expect(groupsOf(g).flatMap(groupHeadRows).every((r) => r.kind === 'agent')).toBe(true);
  });

  it('groups by project alphabetically, keeping status order underneath each project', () => {
    const north = lane('/r/north', [at('claude:claude:n1', 'idle', 60_000), at('claude:claude:n2', 'needs', 120_000)], { project: 'Northwind' });
    const atlas = lane('/r/atlas', [at('claude:claude:a1', 'working', 30_000)], { project: 'Atlas' });
    const g = groupSessions(sessionSections(rowsOf([north, atlas]), 'status'), 'project', opts());
    expect(g.groups.map((x) => [x.key, x.project, x.rows.map((r) => r.session.key)])).toEqual([
      ['Atlas', 'Atlas', ['claude:claude:a1']],
      ['Northwind', 'Northwind', ['claude:claude:n2', 'claude:claude:n1']],
    ]);
  });

  it('keeps a helper under its session, in the session’s group, whatever worktree it works in', () => {
    const boss = at('claude:claude:boss', 'idle', 60_000);
    const help = { ...at('claude:claude:help', 'working', 30_000), helper: { parent: 'claude:claude:boss' } };
    const home = lane('/r/home', [boss]);
    const away = lane('/r/away', [help]);
    const secs = sessionSections(placeHelpers(rowsOf([home, away]), false), 'status');
    const g = groupSessions(secs, 'worktree', opts());
    expect(g.groups.map((x) => [x.key, x.rows.map((r) => [r.session.key, !!r.nested])])).toEqual([
      ['/r/home', [['claude:claude:boss', false], ['claude:claude:help', true]]],
    ]);
  });
});

describe('the Kanban view’s columns', () => {
  /** A board that takes in everything in Acme. */
  const everything: BoardDoc = { id: 'b-all', name: 'Everything', project: 'Acme', rule: {}, added: [], removed: [] };
  /** A board's columns, by id, with the keys of their cards: one that takes in everything by default. */
  const cols = (todoRows: TodoItem[], todos: Todo[], sessions: SessionItem[], prs: PrItem[], doneSince: number, board: BoardDoc = everything) => {
    const subjects = subjectsOf({ todoItems: todoRows, todos, sessionItems: sessions, lanes: [], prs });
    const member = memberTest(board, subjects, NOW);
    return Object.fromEntries(kanbanColumns({ todoRows, todos, sessions, prs, doneSince, board, subjects, member, now: NOW }).map((c) => [c.id, c.cards.map((r) => r.key)]));
  };
  const todoOf = (t: Todo, lanes: Lane[] = []) => todoItem(t, new Map(lanes.map((l) => [l.id, l])), sessionHomes(lanes), new Map());

  it('puts todos where the Todo view lists them: Ready then Waiting under To do, In review by its mark or its PR', () => {
    const open = lane('/r/open', [], { pr: fx.pr({ state: 'open' }) });
    const draft = lane('/r/draft', [], { pr: fx.pr({ state: 'draft' }) });
    const merged = lane('/r/merged', [], { pr: fx.pr({ state: 'merged' }) });
    // Its PR's checks running, and one GitHub would merge: the PR's loop, split by whose turn it is.
    const checking = lane('/r/checking', [], { pr: fx.pr({ number: 9, checks: fx.checks({ pending: 2 }) }) });
    const mergeable = lane('/r/mergeable', [], { pr: fx.pr({ number: 10, state: 'approved', merge: 'clean', checks: fx.checks({ passed: 3 }) }) });
    const lanes = [open, draft, merged, checking, mergeable];
    const todos = [
      fx.todo({ id: 'wait', dependsOn: ['ready'] }),
      fx.todo({ id: 'ready' }),
      fx.todo({ id: 'doing', status: 'in-progress' }),
      fx.todo({ id: 'marked', status: 'in-progress', review: { note: '', since: NOW } }),
      fx.todo({ id: 'pr', status: 'in-progress', worktrees: ['/r/open'] }),
      fx.todo({ id: 'drafting', status: 'in-progress', worktrees: ['/r/draft'] }),
      fx.todo({ id: 'landed', status: 'in-progress', worktrees: ['/r/merged'] }),
      fx.todo({ id: 'checking', status: 'in-progress', worktrees: ['/r/checking'] }),
      fx.todo({ id: 'mergeable', status: 'in-progress', worktrees: ['/r/mergeable'] }),
      fx.todo({ id: 'done', status: 'done', doneAt: NOW - DAY }),
      fx.todo({ id: 'long-done', status: 'done', doneAt: NOW - 30 * DAY }),
      // Archived, it's on no board, whatever its status.
      fx.todo({ id: 'archived', status: 'in-progress', archivedAt: NOW }),
      fx.todo({ id: 'archived-done', status: 'done', doneAt: NOW, archivedAt: NOW }),
    ];
    expect(cols(todos.map((t) => todoOf(t, lanes)), todos, [], [], NOW - 7 * DAY)).toEqual({
      todo: ['todo:ready', 'todo:wait'],
      progress: ['todo:doing', 'todo:drafting'],
      validating: ['todo:checking'],
      review: ['todo:marked', 'todo:pr', 'todo:landed'],
      ready: ['todo:mergeable'],
      done: ['todo:done'],
    });
  });

  it('gives a session on no todo a card by its PR and how its turn ended', () => {
    const s = (key: string, over: Partial<Session> = {}) => session(key, over);
    const reviewing = lane('/r/a', [s('claude:claude:pr')], { pr: fx.pr({ state: 'changes' }) });
    const mergeable = lane('/r/g', [s('claude:claude:ready')], { pr: fx.pr({ number: 11, merge: 'clean' }) });
    const mergedIdle = lane('/r/b', [s('claude:claude:merged', { live: true })], { pr: fx.pr({ state: 'merged' }) });
    const mergedBusy = lane('/r/c', [s('claude:claude:busy', { status: 'working' })], { pr: fx.pr({ state: 'merged' }) });
    const landed = lane('/r/d', [s('claude:claude:landed', { status: 'unread', insight: { landing: 'landed' } }), s('claude:claude:mine', { live: true }), s('claude:claude:helper', { helper: { parent: 'claude:claude:mine' }, status: 'working' })]);
    // One that ended and that you've seen has gone on, unless its PR waits on its reviewers.
    const gone = lane('/r/e', [s('claude:claude:gone'), s('claude:claude:landed-long-ago', { insight: { landing: 'landed' } })]);
    // A session still at work on a done todo has a card of its own; one on an open todo is on its card.
    const doneOn = lane('/r/f', [s('claude:claude:after', { status: 'working' })]);
    const lanes = [reviewing, mergedIdle, mergedBusy, landed, gone, doneOn, mergeable];
    const todos = [fx.todo({ id: 'open', status: 'in-progress', sessions: ['claude:claude:mine'] }), fx.todo({ id: 'old', status: 'done', doneAt: NOW - 30 * DAY, sessions: ['claude:claude:after'] })];
    const out = cols(todos.map((t) => todoOf(t, lanes)), todos, sessionItemsOf(lanes), [], NOW - 7 * DAY);
    expect(out.review).toEqual(['/r/a::claude:claude:pr']);
    expect(out.ready).toEqual(['/r/g::claude:claude:ready']);
    expect(out.done.sort()).toEqual(['/r/b::claude:claude:merged', '/r/d::claude:claude:landed']);
    // A helper at work is its session's.
    expect(out.progress.sort()).toEqual(['/r/c::claude:claude:busy', '/r/f::claude:claude:after', 'todo:open']);
  });

  it('puts what waits on you first in a column, a todo by its most urgent session, the rest by your last prompt', () => {
    const waitedLong = session('claude:claude:a', { status: 'needs', statusSince: NOW - 9000 });
    const waitedLess = session('claude:claude:b', { status: 'needs', statusSince: NOW - 1000 });
    const yourTurn = session('claude:claude:c', { status: 'unread', statusSince: NOW - 5000 });
    const working = session('claude:claude:d', { status: 'working', statusSince: NOW - 5000 });
    const snoozed = session('claude:claude:e', { status: 'needs', statusSince: NOW - 99_000, snoozedUntil: NOW + 60_000, lastPromptAt: NOW - 50_000 });
    const quiet = session('claude:claude:f', { lastPromptAt: NOW - 100 });
    const l = lane('/r/app', [waitedLong, waitedLess, yourTurn, working, snoozed, quiet]);
    const todo = fx.todo({ id: 't', status: 'in-progress', sessions: [quiet.key, waitedLess.key], updatedAt: NOW - 70_000 });
    const lonely = fx.todo({ id: 'lonely', status: 'in-progress', updatedAt: NOW - 20_000 });
    const items = sessionItemsOf([l]);
    const out = cols([todoOf(todo, [l]), todoOf(lonely, [l])], [todo, lonely], items, [], 0);
    expect(out.progress).toEqual(['/r/app::claude:claude:a', 'todo:t', '/r/app::claude:claude:c', '/r/app::claude:claude:d', 'todo:lonely', '/r/app::claude:claude:e']);
  });

  it('holds on a board what its rule takes in and what was added, less what was taken off', () => {
    const l = lane('/r/app', [session('claude:claude:in', { status: 'working' }), session('claude:claude:hand'), session('claude:claude:out', { status: 'working' })]);
    const todos = [fx.todo({ id: 'rel', labels: ['l-rel'] }), fx.todo({ id: 'other' }), fx.todo({ id: 'off', labels: ['l-rel'] })];
    const rows = todos.map((t) => todoOf(t, [l]));
    const board: BoardDoc = { id: 'b-1', name: 'Release', project: 'Acme', rule: { labels: ['l-rel'] }, added: ['session:claude:claude:hand'], removed: ['todo:off'] };
    // A session added by hand has a card though its turn ended and you've seen it.
    expect(cols(rows, todos, sessionItemsOf([l]), [], 0, board)).toEqual({ todo: ['todo:rel'], progress: ['/r/app::claude:claude:hand'], validating: [], review: [], ready: [], done: [] });
    const hand: BoardDoc = { ...board, rule: null, added: ['todo:other', 'worktree:/r/app'] };
    // A worktree on the board brings its sessions worth a card, but not one taken off.
    expect(cols(rows, todos, sessionItemsOf([l]), [], 0, hand)).toEqual({ todo: ['todo:other'], progress: ['/r/app::claude:claude:in', '/r/app::claude:claude:out'], validating: [], review: [], ready: [], done: [] });
    expect(cols(rows, todos, sessionItemsOf([l]), [], 0, { ...hand, removed: ['session:claude:claude:out'] }).progress).toEqual(['/r/app::claude:claude:in']);
    // Nor on a board that takes in everything, which holds every worktree.
    expect(cols(rows, todos, sessionItemsOf([l]), [], 0, { ...everything, removed: ['session:claude:claude:in'] }).progress).toEqual(['/r/app::claude:claude:out']);
  });

  it('counts in its labels only the sessions it shows as cards of their own', () => {
    const bug: Label = { id: 'l-bug', name: 'Bug', color: 'red' };
    const l = lane('/r/app', [session('claude:claude:on', { status: 'working', labels: [bug] }), session('claude:claude:seen', { status: 'idle', live: false, labels: [bug] }), session('claude:claude:off', { status: 'working', labels: [bug] })]);
    const sessions = sessionItemsOf([l]);
    const board: BoardDoc = { ...everything, removed: ['session:claude:claude:off'] };
    const member = memberTest(board, subjectsOf({ todoItems: [], todos: [], sessionItems: sessions, lanes: [l], prs: [] }), NOW);
    const cards = kanbanSessionCards({ todoRows: [], todos: [], sessions, prs: [], doneSince: 0, board, member });
    // Not one whose turn ended that you've seen, nor one taken off the board.
    expect(todoLabelOptions([], [bug], {}, cards).map((o) => [o.id, o.count])).toEqual([['l-bug', 1]]);
  });

  it('shows each card put on a board by hand, as `board show` sees it: an archived session in Done, a helper, a todo done long ago', () => {
    const lead = session('claude:claude:lead', { live: true });
    const marked = session('claude:claude:marked', { archived: true, status: 'stopped' });
    const review = session('codex:codex:review', { helper: { parent: lead.key } });
    const l = lane('/r/app', [lead, marked, session('claude:claude:gone', { archived: true }), review, session('codex:codex:other-review', { helper: { parent: lead.key } })]);
    const todos = [fx.todo({ id: 'old', project: 'Acme', status: 'done', doneAt: NOW - 30 * DAY }), fx.todo({ id: 'older', project: 'Acme', status: 'done', doneAt: NOW - 30 * DAY })];
    const doc: BoardDoc = { id: 'b-1', name: 'Shipped', project: 'Acme', rule: null, added: ['session:claude:claude:marked', 'session:codex:codex:review', 'todo:old', 'worktree:/r/app'], removed: [] };
    const { columns, archived } = kanbanOf(fx.board({ lanes: [l], todos }), [l], doc, NOW);
    // The worktree brings its session at work; the helper and the archived session it doesn't bring.
    expect(Object.fromEntries(columns.map((c) => [c.id, c.cards.map((r) => r.key)]))).toEqual({
      todo: [],
      progress: ['/r/app::claude:claude:lead', '/r/app::codex:codex:review'],
      validating: [],
      review: [],
      ready: [],
      done: ['/r/app::claude:claude:marked', 'todo:old'],
    });
    expect(archived.map((r) => r.session.key)).toEqual(['claude:claude:marked']);
    // Nor does a board that takes in everything show an archived session or a helper it doesn't have by hand.
    const own = kanbanOf(fx.board({ lanes: [l], todos }), [l], everything, NOW);
    expect(own.columns.flatMap((c) => c.cards.map((r) => r.key))).toEqual(['/r/app::claude:claude:lead']);
  });

  it('folds Done to a rail till it’s opened, and an empty Validating or Ready to merge till a card comes', () => {
    const at = (id: string, cards: number, opened = false) => {
      const column = STAGE_COLUMNS.find((c) => c.id === id) as BoardColumn;
      const card = todoOf(fx.todo());
      return columnShown({ column, stage: stageOfColumn(column), cards: Array.from({ length: cards }, () => card) }, opened);
    };
    expect([at('todo', 0), at('progress', 0), at('review', 0)]).toEqual([true, true, true]);
    expect([at('validating', 0), at('ready', 0), at('done', 3)]).toEqual([false, false, false]);
    expect([at('validating', 1), at('ready', 2), at('validating', 0, true), at('done', 3, true)]).toEqual([true, true, true, true]);
    // A column of your own folds only when you said it should.
    expect(columnShown({ column: { id: 'mine', name: 'Mine', rule: { stages: ['ready'], labels: ['l-1'] }, sort: 'hand' }, stage: null, cards: [] }, false)).toBe(true);
  });

  it('gives an archived session on an open todo a card of its own, as the todo’s card doesn’t list it', () => {
    const marked = session('claude:claude:marked', { archived: true, status: 'stopped' });
    const l = lane('/r/app', [marked]);
    const todos = [fx.todo({ id: 'open', project: 'Acme', status: 'in-progress', sessions: [marked.key] })];
    const doc: BoardDoc = { ...everything, added: ['session:claude:claude:marked'] };
    const { columns } = kanbanOf(fx.board({ lanes: [l], todos }), [l], doc, NOW);
    expect(Object.fromEntries(columns.map((c) => [c.id, c.cards.map((r) => r.key)]))).toEqual({ todo: [], progress: ['todo:open'], validating: [], review: [], ready: [], done: ['/r/app::claude:claude:marked'] });
  });

  it('shows on its canvas what its Kanban shows, but done todos, with the sessions on open todos, the open PRs it holds and what was added by hand', () => {
    const mine = session('claude:claude:mine', { status: 'working' });
    const seen = session('claude:claude:seen');
    const helper = session('codex:codex:help', { helper: { parent: mine.key }, status: 'working' });
    const l = lane('/r/app', [mine, seen, helper]);
    const other = lane('/r/old', []);
    const todos = [
      fx.todo({ id: 'open', project: 'Acme', status: 'in-progress', sessions: [mine.key] }),
      fx.todo({ id: 'done', project: 'Acme', status: 'done', doneAt: NOW - DAY }),
      fx.todo({ id: 'kept', project: 'Acme', status: 'done', doneAt: NOW - 30 * DAY }),
    ];
    const prs = [fx.prItem({ key: 'acme/app#1', project: 'Acme', state: 'open' }), fx.prItem({ key: 'acme/app#2', project: 'Acme', state: 'merged' }), fx.prItem({ key: 'acme/app#3', project: 'Acme', state: 'closed' })];
    const doc: BoardDoc = { ...everything, added: ['todo:kept', 'pr:acme/app#3', 'worktree:/r/old'] };
    const { shows, columns } = kanbanOf(fx.board({ lanes: [l, other], todos, prs }), [l, other], doc, NOW);
    expect([...shows].sort()).toEqual(['pr:acme/app#1', 'pr:acme/app#3', 'session:claude:claude:mine', 'todo:kept', 'todo:open', 'worktree:/r/old']);
    // The Kanban has the done todo, and its todo's card lists the session at work on it.
    expect(columns.flatMap((c) => c.cards.map((r) => r.key)).sort()).toEqual(['todo:done', 'todo:kept', 'todo:open']);
    // A rule's board shows what it takes in alone.
    const sessionsOnly: BoardDoc = { ...everything, rule: { kinds: ['session'] } };
    expect([...kanbanOf(fx.board({ lanes: [l, other], todos, prs }), [l, other], sessionsOnly, NOW).shows]).toEqual(['session:claude:claude:mine']);
    // A board with a todo has what its card lists, the session at work on it, a card of its own;
    // but not one taken off.
    const todoOnly: BoardDoc = { ...everything, rule: null, added: ['todo:open'] };
    expect([...kanbanOf(fx.board({ lanes: [l, other], todos, prs }), [l, other], todoOnly, NOW).shows].sort()).toEqual(['session:claude:claude:mine', 'todo:open']);
    expect([...kanbanOf(fx.board({ lanes: [l, other], todos, prs }), [l, other], { ...todoOnly, removed: ['session:claude:claude:mine'] }, NOW).shows]).toEqual(['todo:open']);
  });

  it('shows a project’s board under All projects from that project’s work alone', () => {
    const here = lane('/r/app', [session('claude:claude:here')]);
    const there = lane('/r/site', [session('claude:claude:there')], { project: 'Atlas' });
    const todos = [fx.todo({ id: 'mine', project: 'Acme' }), fx.todo({ id: 'theirs', project: 'Atlas' }), fx.todo({ id: 'loose' })];
    const items = todos.map((t) => todoItem(t, new Map(), new Map(), new Map()));
    const prs = [fx.prItem({ key: 'acme/app#1', project: 'Acme' }), fx.prItem({ key: 'atlas/site#2', project: 'Atlas' })];
    const all: Parameters<typeof boardPart>[2] = { lanes: [here, there], sessions: sessionItemsOf([here, there]), todoItems: items, todoRows: items.slice(0, 2), prs };
    const acme = boardPart('Acme', ALL_PROJECTS, all, [here, there]);
    expect(acme.lanes).toEqual([here]);
    expect(acme.sessions.map((r) => r.session.key)).toEqual(['claude:claude:here']);
    expect(acme.todoItems.map((r) => r.todo.id)).toEqual(['mine']);
    expect(acme.todoRows.map((r) => r.todo.id)).toEqual(['mine']);
    expect(acme.prs.map((p) => p.key)).toEqual(['acme/app#1']);
    // A board of the project shown, or of All projects, is of what the window has.
    expect(boardPart(ALL_PROJECTS, ALL_PROJECTS, all, [here, there])).toBe(all);
    expect(boardPart('Acme', 'Acme', all, [here, there])).toBe(all);
  });

  it('knows which project a thing on a board is in', () => {
    const here = lane('/r/app', [session('claude:claude:here')]);
    const there = lane('/r/site', [session('claude:claude:there')], { project: 'Atlas' });
    const gone = lane('/r/old', [session('claude:claude:archived', { archived: true })], { project: 'Atlas' });
    const has = { lanes: [here, there, gone], todos: [fx.todo({ id: 't', project: 'Atlas' })], prs: [fx.prItem({ key: 'acme/app#1', project: 'Acme' })] };
    expect(projectOfCard('session', 'claude:claude:there', has)).toBe('Atlas');
    // An archived session is in its project too, though no view but Archived lists it.
    expect(projectOfCard('session', 'claude:claude:archived', has)).toBe('Atlas');
    expect(projectOfCard('worktree', '/r/app', has)).toBe('Acme');
    expect(projectOfCard('todo', 't', has)).toBe('Atlas');
    expect(projectOfCard('pr', 'acme/app#1', has)).toBe('Acme');
    expect(projectOfCard('session', 'claude:claude:gone', has)).toBeNull();
  });

  it('keeps the sessions a board has by hand however old, as the age filter does pins', () => {
    const old = session('claude:claude:old', { lastActivity: NOW - 30 * DAY });
    const l = lane('/r/app', [old, session('claude:claude:also-old', { lastActivity: NOW - 30 * DAY })]);
    const doc: BoardDoc = { id: 'b-1', name: 'Shipped', project: 'Acme', rule: null, added: ['session:claude:claude:old', 'todo:t'], removed: [] };
    expect([...addedSessions(doc)]).toEqual(['claude:claude:old']);
    expect(shownSessionsOf(sessionItemsOf([l]), NOW - DAY, addedSessions(doc), '', []).map((r) => r.session.key)).toEqual(['claude:claude:old']);
    expect(archivedOn([l], doc)).toEqual([]);
  });

  it('puts cards in a board’s own columns: the first whose rule takes it, else where it was put, else the first without a rule', () => {
    const todos = [fx.todo({ id: 'bug', labels: ['l-bug'] }), fx.todo({ id: 'put' }), fx.todo({ id: 'rest' }), fx.todo({ id: 'w', dependsOn: ['rest'] })];
    const rows = todos.map((t) => todoOf(t));
    const columns: BoardColumn[] = [
      { id: 'bugs', name: 'Bugs', rule: { labels: ['l-bug'] }, sort: 'move' },
      { id: 'inbox', name: 'Inbox', sort: 'hand' },
      { id: 'later', name: 'Later', sort: 'hand' },
    ];
    const board: BoardDoc = { id: 'b-1', name: 'Mine', project: 'Acme', rule: {}, added: [], removed: [], columns, placed: { 'todo:put': 'later', 'todo:bug': 'later' }, order: ['todo:rest'] };
    // The board's own order, what waits after the rest.
    expect(cols(rows, todos, [], [], 0, board)).toEqual({ bugs: ['todo:bug'], inbox: ['todo:rest', 'todo:w'], later: ['todo:put'] });
    // With every column ruled, what none takes goes in No column.
    const ruled: BoardDoc = { ...board, columns: [columns[0]] };
    expect(cols(rows, todos, [], [], 0, ruled)).toEqual({ bugs: ['todo:bug'], '': ['todo:put', 'todo:rest', 'todo:w'] });
  });
});

describe('the PRs view’s lists', () => {
  const s = session('claude:claude:s');
  const holder = lane('/r/feature', [s]);
  const laneById = new Map([[holder.id, holder]]);
  const index = sessionIndexOf([holder]);

  it('indexes each session by its worktree and key', () => {
    expect([...index.keys()]).toEqual(['/r/feature::claude:claude:s']);
  });

  it('makes a PR’s row with the worktree that holds it and the sessions that worked on it, as they’re listed', () => {
    const pr = fx.prItem({ lanes: ['/r/feature', '/r/gone'], sessions: [{ lane: '/r/feature', key: 'claude:claude:s' }, { lane: '/r/gone', key: 'x' }] });
    const row = prRowOf(pr, laneById, index);
    expect(row.key).toBe('pr:acme/app#7');
    expect(row.lane).toBe(holder);
    expect(row.sessions).toEqual([{ lane: holder, session: s }]);
    expect(row.places.map((p) => [p.lane.id, p.holds])).toEqual([['/r/feature', true]]);
  });

  it('lists the sessions another Mac says worked on a PR after this Mac’s, under their worktrees there', () => {
    const there = session('@9f8e7d6c5b:claude:claude:t');
    const mini = lane('@9f8e7d6c5b:/r/fix', [there]);
    const lanes = [holder, mini];
    const pr = fx.prItem({ key: 'Acme/App#7', lanes: ['/r/feature'], sessions: [{ lane: '/r/feature', key: 'claude:claude:s' }] });
    // Keyed in lowercase, since its checkout may spell the repo otherwise; one whose worktree the
    // views leave out (that Mac narrowed away) isn't listed.
    const elsewhere = { 'acme/app#7': [{ lane: mini.id, key: there.key, pushes: 0 }, { lane: '@0000000000:/r/x', key: '@0000000000:claude:claude:y', pushes: 0 }] };
    const row = prRowOf(pr, new Map(lanes.map((l) => [l.id, l])), sessionIndexOf(lanes), elsewhere);
    expect(row.sessions).toEqual([{ lane: holder, session: s }, { lane: mini, session: there }]);
    expect(row.places.map((p) => [p.lane.id, p.holds, p.sessions.map((x) => x.key)])).toEqual([['/r/feature', true, ['claude:claude:s']], [mini.id, false, [there.key]]]);
    expect(prRowOf(pr, laneById, index, elsewhere).sessions).toEqual([{ lane: holder, session: s }]);
    expect(prRowsOf([pr], 0, new Set(), '', [], new Map(lanes.map((l) => [l.id, l])), sessionIndexOf(lanes), undefined, elsewhere)[0].sessions).toHaveLength(2);
    // One that Mac lists as a visitor in the PR's worktree there, working in its own, is found as
    // that visitor, which lends the PR none of its status.
    const visiting = { ...session('@9f8e7d6c5b:claude:claude:w'), status: 'working' as const, visitor: 'made this worktree' };
    const made = lane('@9f8e7d6c5b:/r/made', [visiting]);
    const own = lane('@9f8e7d6c5b:/r/own', [{ ...visiting, visitor: null }]);
    const all = [holder, made, own];
    const fromThere = { 'acme/app#7': [{ lane: made.id, key: visiting.key, pushes: 0 }] };
    const r = prRowOf({ ...pr, sessions: [] }, new Map(all.map((l) => [l.id, l])), sessionIndexOf(all), fromThere);
    expect(r.sessions).toEqual([{ lane: made, session: visiting }]);
    expect(prIn(r, 'working')).toBe(false);
    // A bot that Mac lists only through a helper of its own is listed with the PR, and its work
    // isn't the PR's, as that Mac's own PRs view has it.
    const bot = { ...session('@9f8e7d6c5b:claude:claude:bot'), status: 'working' as const };
    const botLane = lane('@9f8e7d6c5b:/r/main', [bot]);
    const withBot = [holder, botLane];
    const helped = { 'acme/app#7': [{ lane: botLane.id, key: bot.key, pushes: 0, viaHelper: true }] };
    const b = prRowOf({ ...pr, sessions: [] }, new Map(withBot.map((l) => [l.id, l])), sessionIndexOf(withBot), helped);
    expect(b.sessions).toEqual([{ lane: botLane, session: bot, viaHelper: true }]);
    expect(prIn(b, 'working')).toBe(false);
  });

  it('lists a teammate’s sessions on a PR after yours, their agent’s work not yours to wait on', () => {
    const theirs = { ...session('team:r1:laptop:s1'), status: 'working' as const };
    const sams = lane('team:r1:laptop:w1', [theirs], { teammate: { name: 'Sam', person: 'sam', room: 'r1', owner: 'laptop', offline: false } });
    const mini = { 'acme/app#7': [{ lane: '@9f8e7d6c5b:/r/fix', key: '@9f8e7d6c5b:claude:claude:t', pushes: 0 }] };
    const team = { 'acme/app#7': [{ lane: sams.id, key: theirs.key, pushes: 0 }], 'acme/app#8': [{ lane: sams.id, key: theirs.key, pushes: 0 }] };
    const both = prSessionsWith(mini, team);
    expect(both['acme/app#7'].map((x) => x.key)).toEqual(['@9f8e7d6c5b:claude:claude:t', theirs.key]);
    expect(both['acme/app#8'].map((x) => x.key)).toEqual([theirs.key]);
    expect(prSessionsWith(mini, {})).toBe(mini);
    // Its worktrees are no lane a view here lists, so only the sessions' index has them.
    const row = prRowOf(fx.prItem({ lanes: ['/r/feature'], sessions: [{ lane: '/r/feature', key: s.key }] }), laneById, sessionIndexOf([holder, sams]), both);
    expect(row.sessions).toEqual([{ lane: holder, session: s }, { lane: sams, session: theirs }]);
    expect(row.primary).toBeNull();
    expect(prIn(row, 'working')).toBe(false);
  });

  it('takes this Mac’s primary session of a PR, else the one another machine says is its primary there', () => {
    const device = { name: 'Mac mini', short: '9f8e7d6c5b', color: 'blue' as const, online: true, lastSeen: null };
    const opener = session('@9f8e7d6c5b:claude:claude:o');
    const helper = session('@9f8e7d6c5b:claude:claude:h');
    const mini = lane('@9f8e7d6c5b:/r/fix', [opener, helper], { device });
    const lanes = [holder, mini];
    const byId = new Map(lanes.map((l) => [l.id, l]));
    const elsewhere = { 'acme/app#7': [{ lane: mini.id, key: helper.key, pushes: 0 }, { lane: mini.id, key: opener.key, pushes: 0, primary: 'opened' as const }] };
    // None here: the mini's, which the mini's nudges tell.
    const theirs = prRowOf(fx.prItem({ lanes: [], sessions: [] }), byId, sessionIndexOf(lanes), elsewhere);
    expect(theirs.primary).toEqual({ key: opener.key, by: 'opened', pushes: 0, machine: 'Mac mini' });
    // One here: this Mac's, the one its own nudges tell and its menu picks.
    const ours = prRowOf(fx.prItem({ lanes: ['/r/feature'], sessions: [{ lane: '/r/feature', key: s.key, pushes: 2 }], primary: s.key, primaryBy: 'pushed' }), byId, sessionIndexOf(lanes), elsewhere);
    expect(ours.primary).toEqual({ key: s.key, by: 'pushed', pushes: 2 });
    // The mini's isn't taken while the views leave that machine out.
    expect(prRowOf(fx.prItem({ lanes: [], sessions: [] }), laneById, index, elsewhere).primary).toBeNull();
  });

  it('shows PRs updated since the cutoff and pinned ones, then the search and the filters', () => {
    const fresh = fx.prItem({ number: 1, title: 'Fresh', updatedAt: NOW });
    const stale = fx.prItem({ number: 2, title: 'Stale', updatedAt: NOW - 5 * DAY, state: 'merged' });
    const cutoff = NOW - DAY;
    expect(prRowsOf([fresh, stale], cutoff, new Set(), '', [], laneById, index).map((r) => r.pr.number)).toEqual([1]);
    expect(prRowsOf([fresh, stale], cutoff, new Set([stale.key]), '', [], laneById, index).map((r) => r.pr.number)).toEqual([1, 2]);
    expect(prRowsOf([fresh, stale], 0, new Set(), 'stale', [], laneById, index).map((r) => r.pr.number)).toEqual([2]);
    expect(prRowsOf([fresh, stale], 0, new Set(), '', ['review'], laneById, index).map((r) => r.pr.number)).toEqual([1]);
  });

  describe('how far they’ve come from GitHub', () => {
    const own = lane('/r/feature', [], { repoSlug: 'acme/app', branch: 'feature' });
    const searched = lane('/r/web', [], { repoSlug: 'acme/web' });
    const github = { key: 'github', title: 'Signed out of GitHub', text: 'Signed out of GitHub' };
    const of = (lanes: Lane[], over: Partial<Board>) => fx.board({ lanes, ...over });

    it('waits on GitHub’s first poll for a repo only the search for your reviews reads', () => {
      expect(prsRead(of([searched], { githubPolled: false }), 'Acme')).toBe('coming');
      expect(prsRead(of([searched], { githubPolled: true }), 'Acme')).toBe('read');
    });

    it('waits on a repo read in full until its read comes, whether or not the poll has ended', () => {
      expect(prsRead(of([own], { githubPolled: true, githubCurrent: { 'acme/app': null } }), 'Acme')).toBe('coming');
      expect(prsRead(of([own], { githubPolled: true, githubCurrent: { 'acme/app': NOW } }), 'Acme')).toBe('read');
      // Read before the poll that brings the search has ended: its PRs are in.
      expect(prsRead(of([own], { githubPolled: false, githubCurrent: { 'acme/app': NOW } }), 'Acme')).toBe('read');
      // Any of the project's repos not in yet holds the rest.
      expect(prsRead(of([own, searched], { githubPolled: true, githubCurrent: { 'acme/app': NOW } }), 'Acme')).toBe('read');
      expect(prsRead(of([own, searched], { githubPolled: false, githubCurrent: { 'acme/app': NOW } }), 'Acme')).toBe('coming');
    });

    it('goes by the project shown’s repos, every project’s for all of them', () => {
      const other = lane('/r/other', [], { project: 'Other', repoSlug: 'acme/other', branch: 'feature' });
      const board = of([own, other], { githubPolled: true, githubCurrent: { 'acme/app': NOW, 'acme/other': null } });
      expect(prsRead(board, 'Acme')).toBe('read');
      expect(prsRead(board, 'Other')).toBe('coming');
      expect(prsRead(board, ALL_PROJECTS)).toBe('coming');
    });

    it('says GitHub is failing rather than waiting while its notice is up', () => {
      expect(prsRead(of([searched], { githubPolled: false, notices: [github] }), 'Acme')).toBe('failing');
      expect(prsRead(of([searched], { githubPolled: true, notices: [github] }), 'Acme')).toBe('read');
      expect(prsRead(of([searched], { githubPolled: false, notices: [{ ...github, key: 'config' }] }), 'Acme')).toBe('coming');
    });

    it('waits on nothing for a project with no repo on GitHub', () => {
      expect(prsRead(of([], { githubPolled: false }), 'Acme')).toBe('read');
      expect(prsRead(of([lane('/r/local', [], { repoSlug: null })], { githubPolled: false }), 'Acme')).toBe('read');
    });
  });

  it('lists merged and closed PRs under Merged & closed, which is folded, unless they’re pinned', () => {
    const merged = fx.prItem({ number: 1, state: 'merged' });
    expect(prInDone(merged, new Set())).toBe(true);
    expect(prInDone(fx.prItem({ number: 2, state: 'closed' }), new Set())).toBe(true);
    expect(prInDone(merged, new Set([merged.key]))).toBe(false);
    for (const state of ['open', 'draft', 'approved', 'changes'] as const) expect(prInDone(fx.prItem({ state }), new Set())).toBe(false);
    // The section the view lists it in says the same.
    for (const state of ['open', 'draft', 'approved', 'changes', 'merged', 'closed'] as const) {
      const pr = fx.prItem({ state });
      expect(prSections([prRowOf(pr, laneById, index)])[0].id === 'done').toBe(prInDone(pr, new Set()));
    }
  });
});

describe('ageListingPr', () => {
  const ages = [
    { id: '1d', ms: DAY },
    { id: '3d', ms: 3 * DAY },
    { id: '7d', ms: 7 * DAY },
    { id: 'all', ms: 0 },
  ] as const;
  const old = fx.prItem({ number: 4, updatedAt: NOW - 5 * DAY });

  it('widens the age filter as little as lists a PR asked to be shown', () => {
    expect(ageListingPr(old, new Set(), ages, '1d', NOW)).toBe('7d');
    expect(ageListingPr(old, new Set(), ages, '3d', NOW)).toBe('7d');
    expect(ageListingPr(fx.prItem({ updatedAt: NOW - 10 * DAY }), new Set(), ages, '1d', NOW)).toBe('all');
    // What it widens to lists it, by the rule the PRs view goes by.
    expect(prRowsOf([old], NOW - 7 * DAY, new Set(), '', [], new Map(), sessionIndexOf([])).map((r) => r.pr.number)).toEqual([4]);
  });

  it('leaves the filter alone when it lists the PR already', () => {
    expect(ageListingPr(old, new Set(), ages, '7d', NOW)).toBeNull();
    expect(ageListingPr(old, new Set(), ages, 'all', NOW)).toBeNull();
    expect(ageListingPr(fx.prItem({ updatedAt: NOW - DAY / 2 }), new Set(), ages, '1d', NOW)).toBeNull();
    // A pinned PR is listed whatever its age.
    expect(ageListingPr(old, new Set([old.key]), ages, '1d', NOW)).toBeNull();
  });
});

describe('ageListingSession', () => {
  const ages = [
    { id: '1d', ms: DAY },
    { id: '3d', ms: 3 * DAY },
    { id: '7d', ms: 7 * DAY },
    { id: 'all', ms: 0 },
  ] as const;
  const l = lane('/r/a');
  const old = session('claude:claude:old', { lastActivity: NOW - 5 * DAY });

  it('widens the age filter as little as lists a session asked to be shown', () => {
    expect(ageListingSession(old, new Set(), ages, '1d', NOW)).toBe('7d');
    expect(ageListingSession(old, new Set(), ages, '3d', NOW)).toBe('7d');
    expect(ageListingSession(session('claude:claude:older', { lastActivity: NOW - 10 * DAY }), new Set(), ages, '1d', NOW)).toBe('all');
    // What it widens to lists it, by the rule the Sessions view goes by.
    expect(shownSessionsOf([item(l, old)], NOW - 3 * DAY, new Set(), '', [])).toEqual([]);
    expect(shownSessionsOf([item(l, old)], NOW - 7 * DAY, new Set(), '', []).map((r) => r.session.key)).toEqual([old.key]);
  });

  it('leaves the filter alone when it lists the session already', () => {
    expect(ageListingSession(old, new Set(), ages, '7d', NOW)).toBeNull();
    expect(ageListingSession(old, new Set(), ages, 'all', NOW)).toBeNull();
    expect(ageListingSession(session('claude:claude:new', { lastActivity: NOW - DAY / 2 }), new Set(), ages, '1d', NOW)).toBeNull();
    // A pinned session is listed whatever its age.
    expect(ageListingSession(old, new Set([old.key]), ages, '1d', NOW)).toBeNull();
  });
});

describe('counts', () => {
  it('says what needs you and what’s your turn in each project, and in all of them', () => {
    const lanes = [lane('/r/a', [session('claude:claude:a', { status: 'needs', lastActivity: NOW })]), lane('/r/b', [session('claude:claude:b', { status: 'unread', lastActivity: NOW })], { project: 'Other' })];
    expect(projectActions(lanes, [project('Acme'), project('Other')], 0, new Set(), '')).toEqual({
      Acme: { needs: 1, unread: 0 },
      Other: { needs: 0, unread: 1 },
      [ALL_PROJECTS]: { needs: 1, unread: 1 },
    });
  });

  it('counts each device’s sessions, this one first', () => {
    const lanes = [lane('/r/a', [session('claude:claude:a', { status: 'needs' })]), lane('@b1:/r/a', [session('@b1:claude:claude:b', { status: 'error' }), session('@b1:claude:claude:c', { status: 'needs' })])];
    expect([...deviceCountsOf(lanes, [{ short: 'b1' }, { short: 'c2' }], needsOn)]).toEqual([
      [null, 1],
      ['b1', 2],
      ['c2', 0],
    ]);
  });
});

describe('sideCounts', () => {
  const glance = (id: string, over: Partial<SideGlance> = {}): SideGlance => ({ id, question: `q ${id}`, asked: 1, running: false, open: false, startedAt: NOW - 1000, lastAt: NOW - 500, ...over });

  it('counts each session’s side conversations as its helpers are, the one answering first and at work', () => {
    const counts = sideCounts({ a: [glance('new'), glance('mid', { running: true, open: true, asked: 3, answeredAt: NOW - 400 }), glance('unseen', { answeredAt: NOW - 400 }), glance('old', { question: '' })], b: [] });
    const a = counts.get('a')!;
    expect([a.count, a.working, a.waiting]).toEqual([4, 1, 0]);
    expect(a.each.map((g) => [g.key, g.title, g.status])).toEqual([
      ['mid', 'q mid', 'working'],
      ['new', 'q new', 'idle'],
      // With an answer you haven't seen.
      ['unseen', 'q unseen', 'unread'],
      ['old', 'A side conversation', 'idle'],
    ]);
    // A session with none has no chip.
    expect(counts.has('b')).toBe(false);
    expect(sideCounts(undefined).size).toBe(0);
  });
});

describe('familiesOf', () => {
  it('takes a section’s rows a session at a time, with the rows nested under it', () => {
    const l = lane('l');
    const row = (key: string, nested = false): SessionItem => ({ ...item(l, session(key)), nested });
    const fams = familiesOf([row('a'), row('a1', true), row('a2', true), row('b'), row('c'), row('c1', true)]);
    expect(fams.map((f) => [f.head.session.key, f.kids.map((k) => k.session.key)])).toEqual([
      ['a', ['a1', 'a2']],
      ['b', []],
      ['c', ['c1']],
    ]);
  });
});

describe('prCardItem', () => {
  it('finds where a PR lives among the worktrees a window has, as the PRs view does', () => {
    const s = session('claude:me:s1');
    const holds = lane('/r/atlas', [s]);
    const visited = lane('/r/kestrel', [session('claude:me:s2')]);
    const pr = fx.prItem({ number: 7, lanes: [holds.id], sessions: [{ lane: holds.id, key: s.key }] });
    const item = prCardItem(pr, [visited, holds]);
    expect(item.pr).toBe(pr);
    expect(item.lane?.id).toBe(holds.id);
    expect(item.sessions.map((x) => x.session.key)).toEqual([s.key]);
    expect(item.places.map((p) => [p.lane.id, p.holds, p.sessions.length])).toEqual([[holds.id, true, 1]]);
  });
});

describe('the Schedules view’s list', () => {
  const lanes = [fx.lane({ id: '/w/app', project: 'Northwind', sessions: [session('claude:claude:a')] }), fx.lane({ id: '/w/atlas', project: 'Atlas' })];
  const item = (id: string, folder: string, over: Partial<ScheduleItem> = {}): ScheduleItem => ({ ...blankSchedule(folder), id, name: id, whenWords: 'Weekdays at 9:00', runs: [], asked: 0, ...over });
  const items = [
    item('Triage', '/w/app'),
    item('Deploys', '/w/atlas', { when: { kind: 'watch', command: 'gh run list', every: '5m', mode: 'lines' }, whenWords: 'When gh run list prints something new' }),
    item('Standup', ''),
    item('Nudge', '', { run: { ...blankSchedule('').run, to: 'session', session: 'claude:claude:a' } }),
  ];
  const names = (xs: ScheduleItem[]) => xs.map((x) => x.name);

  it('lists the project’s, by its worktree or the session it sends to', () => {
    expect(names(schedulesIn(items, lanes, [], 'Northwind', ''))).toEqual(['Triage', 'Nudge']);
    expect(names(schedulesIn(items, lanes, [], 'Atlas', ''))).toEqual(['Deploys']);
    // A chat of its own is in no project: only All projects lists it.
    expect(names(schedulesIn(items, lanes, [], ALL_PROJECTS, ''))).toEqual(['Triage', 'Deploys', 'Standup', 'Nudge']);
  });

  it('lists one that wakes a bot, with no worktree of its own, in its bot’s project', () => {
    const wakes = (id: string, bot: string, folder = '') => item(id, folder, { run: { ...blankSchedule(folder).run, to: 'bot', bot } });
    const bots = [fx.bot({ id: 'b-ops', worktree: '/w/atlas', project: 'Atlas' }), fx.bot({ id: 'b-chat' })];
    const xs = [wakes('Perf triage', 'b-ops'), wakes('Watch CI', 'b-ops', '/w/app'), wakes('Chat', 'b-chat'), wakes('Gone', 'b-gone')];
    expect(names(schedulesIn(xs, lanes, bots, 'Atlas', ''))).toEqual(['Perf triage']);
    // Its own worktree comes first; a bot in a chat of its own, or one that's gone, is in none.
    expect(names(schedulesIn(xs, lanes, bots, 'Northwind', ''))).toEqual(['Watch CI']);
    // A bot whose worktree isn't on the board here still says its project, as it does for one
    // whose own worktree isn't.
    expect(names(schedulesIn(xs, [], [fx.bot({ id: 'b-ops', worktree: '/w/gone', project: 'Atlas' })], 'Atlas', ''))).toEqual(['Perf triage', 'Watch CI']);
  });

  it('narrows to what the find has, by name, when or what it says', () => {
    expect(names(schedulesIn(items, lanes, [], ALL_PROJECTS, 'gh run'))).toEqual(['Deploys']);
    expect(names(schedulesIn(items, lanes, [], 'Northwind', 'standup'))).toEqual([]);
    const cmd = [item('Prune', '/w/app', { run: { ...blankSchedule('/w/app').run, to: 'command', command: 'python3 prune.py' } })];
    expect(names(schedulesIn(cmd, lanes, [], 'Northwind', 'prune.py'))).toEqual(['Prune']);
    // Orchestrators keep their stored names authoritative so searching by what's shown always finds them.
    const orchs = [
      item('Northwind orchestrator', '', { orchestrates: { project: 'Northwind' }, whenWords: 'When something in Northwind needs a look' }),
      item('Orchestrator', '', { id: 'o-renamed', orchestrates: { project: 'Atlas' }, whenWords: 'When something in Atlas needs a look' }),
    ];
    expect(schedulesIn(orchs, lanes, [], ALL_PROJECTS, 'Northwind orchestrator').map((x) => x.id)).toEqual(['Northwind orchestrator']);
    expect(schedulesIn(orchs, lanes, [], 'Atlas', 'Orchestrator').map((x) => x.id)).toEqual(['o-renamed']);
  });

  it('lists the harnesses’ own in the project of the session each wakes, or the folder it starts in', () => {
    const kept = (name: string, over: Partial<HarnessSchedule> = {}): HarnessSchedule => ({ key: name, harness: 'claude', account: 'claude', id: name, kind: 'Loop', name, prompt: 'Check the deploy', whenWords: 'Its loop’s next tick', paused: false, lasts: '', ...over });
    const harness = [
      kept('Loop', { session: 'claude:claude:a' }),
      kept('Nightly', { harness: 'codex', kind: 'Automation', folders: ['/w/atlas'] }),
      kept('Heartbeat', { harness: 'codex', kind: 'Heartbeat', session: 'codex:codex:gone' }),
      // One that starts a thread in each of two folders is in both projects.
      kept('Both', { harness: 'codex', kind: 'Automation', folders: ['/w/app', '/w/atlas'] }),
    ];
    const homes = sessionHomes(lanes);
    const listed = (project: string, query = '') => harnessSchedulesIn(harness, homes, lanes, project, query).map((h) => h.name);
    expect(listed('Northwind')).toEqual(['Loop', 'Both']);
    expect(listed('Atlas')).toEqual(['Nightly', 'Both']);
    // Its session gone from the board, only All projects lists it.
    expect(listed(ALL_PROJECTS)).toEqual(['Loop', 'Nightly', 'Heartbeat', 'Both']);
    expect(listed(ALL_PROJECTS, 'nightly')).toEqual(['Nightly']);
  });

  it('lists in a schedule’s panel its latest run’s sessions and the ones at work, the rest when asked', () => {
    const started = (key: string, from: string, over: Partial<Session> = {}) => session(key, { origin: { key: from, how: 'started' }, ...over });
    const homes = sessionHomes([
      fx.lane({
        id: '/w/app',
        sessions: [
          // Today's triage, and the two sessions it handed what it found to.
          session('claude:claude:today', { status: 'idle', lastActivity: 300 }),
          started('claude:claude:fix-a', 'claude:claude:today', { status: 'working', lastActivity: 320 }),
          started('claude:claude:fix-b', 'claude:claude:today', { status: 'idle', lastActivity: 310 }),
          // Its helper is listed under it in Sessions, not here.
          started('claude:claude:help', 'claude:claude:today', { helper: { parent: 'claude:claude:today' } as Session['helper'] }),
          // Yesterday's, and the one it started that still waits on you.
          session('claude:claude:yesterday', { status: 'idle', lastActivity: 200 }),
          started('claude:claude:fix-c', 'claude:claude:yesterday', { status: 'unread', lastActivity: 210 }),
          started('claude:claude:fix-d', 'claude:claude:yesterday', { status: 'idle', lastActivity: 205 }),
          // The day before's, done with.
          session('claude:claude:before', { status: 'idle', archived: true, lastActivity: 100 }),
        ],
      }),
    ]);
    const run = (key: string, at: number) => ({ at, why: 'Weekdays at 9:00', outcome: 'started' as const, said: '', session: key });
    const triage = { runs: [run('claude:claude:today', 3), run('claude:claude:yesterday', 2), run('claude:claude:before', 1), run('claude:claude:gone', 0)] };
    const keys = (all: boolean) => scheduleSessions(triage, homes, all).rows.map((p) => p.session.key.split(':')[2]);
    expect(keys(false)).toEqual(['today', 'fix-a', 'fix-b', 'fix-c']);
    expect(scheduleSessions(triage, homes, false).more).toBe(3);
    expect(keys(true)).toEqual(['today', 'fix-a', 'fix-b', 'yesterday', 'fix-c', 'fix-d', 'before']);
    // A schedule that keeps one session going lists it once.
    expect(scheduleSessions({ runs: [run('claude:claude:today', 2), run('claude:claude:today', 1)] }, homes, false).rows.map((p) => p.session.key)).toEqual(['claude:claude:today', 'claude:claude:fix-a', 'claude:claude:fix-b']);
    expect(scheduleSessions({ runs: [] }, homes, true)).toEqual({ rows: [], more: 0 });
    // A run's session archived, done with: the one it started that still works is listed all the same.
    const archivedHead = sessionHomes([fx.lane({ id: '/w/app', sessions: [session('claude:claude:old', { archived: true, status: 'idle' }), started('claude:claude:busy', 'claude:claude:old', { status: 'working' })] })]);
    const later = { runs: [run('claude:claude:today', 2), run('claude:claude:old', 1)] };
    expect(scheduleSessions(later, archivedHead, false).rows.map((p) => p.session.key)).toEqual(['claude:claude:busy']);
    // Even if the archived run head has been stripped off live lanes and not yet hydrated, its live
    // started child still appears rather than disappearing with the family.
    const missingHeadHomes = sessionHomes([fx.lane({ id: '/w/app', sessions: [started('claude:claude:busy', 'claude:claude:old', { status: 'working' })] })]);
    expect(scheduleSessions(later, missingHeadHomes, false).rows.map((p) => p.session.key)).toEqual(['claude:claude:busy']);
    // One with a session at work or waiting on you under it never folds away in its group.
    expect(scheduleAtWork(triage, homes)).toBe(true);
    expect(scheduleAtWork({ runs: [run('claude:claude:before', 1)] }, homes)).toBe(false);
    expect(scheduleAtWork({ runs: [] }, homes)).toBe(false);
  });
});

describe('facetChips', () => {
  const repos = (picked: string[]) => [{ id: 'repos' as const, label: 'Repos', picked, options: [
    { id: 'northwind/api', label: 'api', title: 'northwind/api', count: 3 },
    { id: 'atlas/api', label: 'api', title: 'atlas/api', count: 2 },
    { id: 'atlas/web', label: 'web', title: 'atlas/web', count: 1 },
  ] }];

  it('names a pick as the sidebar does, its × by the facet and the pick, its tooltip with the full name', () => {
    expect(facetChips(repos(['atlas/web']))).toEqual([{ facet: 'repos', pick: 'atlas/web', label: 'web', name: 'Repos: web', title: 'Repos: web · atlas/web' }]);
  });

  it('gives picks of the same name their ids, so each chip and its × say which it takes off', () => {
    const chips = facetChips(repos(['northwind/api', 'atlas/api', 'atlas/web']));
    expect(chips.map((c) => c.label)).toEqual(['northwind/api', 'atlas/api', 'web']);
    expect(new Set(chips.map((c) => c.name)).size).toBe(3);
  });

  it('names a label by its name, its description only in the tooltip', () => {
    const labels = [{ id: 'prLabels' as const, label: 'Labels', picked: ['bug', 'urgent'], options: [
      { id: 'bug', label: 'bug', title: 'Needs attention', count: 2 },
      { id: 'urgent', label: 'urgent', title: 'Needs attention', count: 1 },
    ] }];
    expect(facetChips(labels).map((c) => [c.name, c.title])).toEqual([
      ['Labels: bug', 'Labels: bug · Needs attention'],
      ['Labels: urgent', 'Labels: urgent · Needs attention'],
    ]);
  });

  it('keeps a pick no option lists any more by its id', () => {
    expect(facetChips(repos(['kestrel/app']))[0]).toMatchObject({ label: 'kestrel/app', name: 'Repos: kestrel/app', title: 'Repos: kestrel/app' });
  });
});

describe('a card on the canvas, under the find and the status filter', () => {
  const working = session('claude:northwind:kestrel', { title: 'Tidy the importer', status: 'working' });
  const idle = session('claude:northwind:atlas', { title: 'Write the docs', status: 'idle' });
  const app = lane('/r/northwind/app', [working], { project: 'Northwind' });
  const docs = lane('/r/northwind/docs', [idle], { project: 'Northwind' });
  const failing = fx.prItem({ number: 7, title: 'Importer fix', project: 'Northwind', mine: true, checks: fx.checks({ failed: 1 }) });
  const fine = fx.prItem({ number: 8, title: 'Docs', project: 'Northwind' });
  const open = fx.todo({ id: 't1', title: 'Ship the importer', project: 'Northwind', sessions: [working.key] });
  const quiet = fx.todo({ id: 't2', title: 'Plan the docs', project: 'Northwind' });
  const e = entitiesOf(fx.board({ prs: [failing, fine] }), [app, docs], [open, quiet], () => true);
  const todoItems = [open, quiet].map((t) => todoItem(t, new Map([[app.id, app]]), sessionHomes([app, docs]), new Map()));
  const rowOf = (pr: PrItem) => prRowOf(pr, new Map(), sessionIndexOf([]));
  const matches = (ref: 'worktree' | 'session' | 'todo' | 'pr', key: string, query = '', filter: Parameters<typeof cardMatches>[6] = []) => cardMatches({ ref, key }, e, todoItems, rowOf, query, new Map(), filter, '');

  it('matches every card the board has while nothing narrows it, and none it doesn’t have', () => {
    expect([matches('worktree', app.id), matches('session', working.key), matches('todo', 't1'), matches('pr', failing.key)]).toEqual([true, true, true, true]);
    expect([matches('worktree', '/r/gone'), matches('session', 'claude:northwind:gone'), matches('todo', 'gone'), matches('pr', 'acme/app#99')]).toEqual([false, false, false, false]);
  });

  it('goes by the find as each one’s row does in its own view', () => {
    expect([matches('session', working.key, 'importer'), matches('session', idle.key, 'importer')]).toEqual([true, false]);
    expect([matches('todo', 't1', 'importer'), matches('todo', 't2', 'importer')]).toEqual([true, false]);
    expect([matches('pr', failing.key, 'importer'), matches('pr', fine.key, 'importer')]).toEqual([true, false]);
    expect([matches('worktree', app.id, 'importer'), matches('worktree', docs.id, 'importer')]).toEqual([true, false]);
  });

  it('goes by the status filter the same way', () => {
    expect([matches('session', working.key, '', ['working']), matches('session', idle.key, '', ['working'])]).toEqual([true, false]);
    expect([matches('worktree', app.id, '', ['working']), matches('worktree', docs.id, '', ['working'])]).toEqual([true, false]);
    expect([matches('todo', 't1', '', ['working']), matches('todo', 't2', '', ['working'])]).toEqual([true, false]);
    expect([matches('pr', failing.key, '', ['work']), matches('pr', fine.key, '', ['work'])]).toEqual([true, false]);
  });

  it('goes by labels picked through board subjects, with a fallback for a card outside them, and counts them honestly', () => {
    const bug: Label = { id: 'l-bug', name: 'Bug', color: 'red' };
    const ui: Label = { id: 'l-ui', name: 'UI', color: 'blue' };
    const labels = [bug, ui];
    const own = session('claude:northwind:own', { title: 'Own label', status: 'working', labels: [{ id: 'l-other-mac', name: 'bug', color: 'teal' }] });
    const onTodo = session('claude:northwind:linked', { title: 'Linked to todo', status: 'idle' });
    const plain = session('claude:northwind:plain', { title: 'Plain', status: 'idle' });
    const lOwn = lane('/r/northwind/own', [own], { project: 'Northwind' });
    const lLinked = lane('/r/northwind/linked', [onTodo], { project: 'Northwind' });
    const lPlain = lane('/r/northwind/plain', [plain], { project: 'Northwind' });
    const tUi = fx.todo({ id: 't-ui', title: 'Polish UI', project: 'Northwind', labels: ['l-ui'], sessions: [onTodo.key] });
    const tPlain = fx.todo({ id: 't-plain', title: 'Other', project: 'Northwind' });
    const lanes = [lOwn, lLinked, lPlain];
    const todos = [tUi, tPlain];
    const ents = entitiesOf(fx.board({ prs: [failing] }), lanes, todos, () => true);
    const items = todos.map((t) => todoItem(t, new Map(lanes.map((l) => [l.id, l])), sessionHomes(lanes), new Map(labels.map((l) => [l.id, l]))));
    const subs = subjectsOf({ todoItems: items, todos, sessionItems: sessionItemsOf(lanes), lanes, prs: [failing], labels });
    const match = (ref: 'worktree' | 'session' | 'todo' | 'pr', key: string, picks: string[], withSubs = subs) =>
      cardMatches({ ref, key }, ents, items, rowOf, '', new Map(), [], '', picks, withSubs, labels);

    // Session wearing the label directly (matched across devices by name) and its worktree.
    expect([match('session', own.key, ['l-bug']), match('worktree', lOwn.id, ['l-bug']), match('session', plain.key, ['l-bug']), match('worktree', lPlain.id, ['l-bug'])]).toEqual([true, true, false, false]);
    // Todo with the label, its linked session, and that session's worktree.
    expect([match('todo', 't-ui', ['l-ui']), match('session', onTodo.key, ['l-ui']), match('worktree', lLinked.id, ['l-ui']), match('todo', 't-plain', ['l-ui'])]).toEqual([true, true, true, false]);
    // PRs carry no todo labels, so they fade when a label is picked.
    expect([match('pr', failing.key, ['l-bug']), match('pr', failing.key, [])]).toEqual([false, true]);
    // A card outside subjects falls back to its own labels.
    expect([match('todo', 't-ui', ['l-ui'], new Map()), match('session', own.key, ['l-bug'], new Map())]).toEqual([true, true]);

    // Canvas label counts equal the number of cards that light up, respecting find and status filter.
    const cards: { ref: 'worktree' | 'session' | 'todo' | 'pr'; key: string }[] = [
      { ref: 'worktree', key: lOwn.id },
      { ref: 'session', key: own.key },
      { ref: 'worktree', key: lLinked.id },
      { ref: 'session', key: onTodo.key },
      { ref: 'todo', key: 't-ui' },
      { ref: 'todo', key: 't-plain' },
      { ref: 'pr', key: failing.key },
    ];
    const allBase = (it: { ref: 'worktree' | 'session' | 'todo' | 'pr'; key: string }) => cardMatches(it, ents, items, rowOf, '', new Map(), [], '');
    const workingBase = (it: { ref: 'worktree' | 'session' | 'todo' | 'pr'; key: string }) => cardMatches(it, ents, items, rowOf, '', new Map(), ['working'], '');
    expect(canvasLabelOptions(cards, labels, {}, subs, allBase).map((o) => [o.id, o.count])).toEqual([
      ['l-bug', 2],
      ['l-ui', 3],
    ]);
    // Under Working, only the working session and its worktree match, so UI has 0 and drops out.
    expect(canvasLabelOptions(cards, labels, {}, subs, workingBase).map((o) => [o.id, o.count])).toEqual([['l-bug', 2]]);
    // A picked label that's since been deleted is still offered with count 0 so it can be unpicked.
    expect(canvasLabelOptions(cards, labels, { labels: ['l-gone'] }, subs, workingBase).map((o) => [o.id, o.label, o.count])).toEqual([
      ['l-bug', 'Bug', 2],
      ['l-gone', 'Deleted label', 0],
    ]);
  });
});

describe('unreadIn', () => {
  const later = { entry: 2, id: 's-2', name: 'Later', why: 'It’s a kind this version doesn’t know (someday).' };
  const bare = { entry: 5, why: 'It doesn’t read: invalid type.' };
  it('finds the schedules this version can’t read by name, id or why', () => {
    expect(unreadIn([later, bare], '')).toEqual([later, bare]);
    expect(unreadIn([later, bare], 'LATER')).toEqual([later]);
    expect(unreadIn([later, bare], 'someday')).toEqual([later]);
    expect(unreadIn([later, bare], 'invalid')).toEqual([bare]);
  });
});
