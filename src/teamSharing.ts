// What this computer shares with a project's team, for Team settings › Sharing (ui/TeamSharing.tsx):
// the choices and what each goes with, what changing some comes to, in words, and the work they
// share as a teammate sees it.

import type { ProjectFeed, PublishOptions, ShareChoices, SharedSession, SharedWorktree, ShareLevel, Status, TeamView } from './types';

/** What's shared by how much of it, rather than whether. */
export type Leveled = 'bots' | 'protected';
export type Choice = Exclude<keyof PublishOptions, Leveled | 'titlesOnly'>;

interface ChoiceRow<T extends Choice> {
  of: T;
  /** The choice it's part of: with that off, so is this. */
  under?: Choice;
  label: string;
  /** What teammates get with it, where its label doesn't say. */
  says?: string;
  /** What a change to it is called at the sheet's foot. */
  called: string;
}

/** What teammates can see of the work shared, each with its word in Members, which says what every
 *  computer shares (TeamMembers.tsx). */
export const SEES: (ChoiceRow<Exclude<Choice & keyof ShareChoices, 'activity'>> & { word: string })[] = [
  { of: 'titles', label: 'Session titles and emblems', called: 'titles', word: 'Titles' },
  { of: 'conversations', label: 'Conversations', says: 'Prompts and replies, from earlier turns too. They can hold code or secrets, and people can keep copies.', called: 'conversations', word: 'Conversations' },
  { of: 'files', under: 'conversations', label: 'Pictures and files', says: 'The pictures prompts and replies show, and the files agents hand you. No others leave this computer.', called: 'files', word: 'Files' },
  { of: 'helpers', label: 'Helpers', says: 'The sessions your shared sessions start.', called: 'helpers', word: 'Helpers' },
  { of: 'todos', label: 'Todos', says: 'This project’s, linked to a session or not, and whether each is done.', called: 'todos', word: 'Todos' },
];

/** What teammates see nothing, the titles or everything of. */
export const LEVELS: { of: Leveled; label: string; called: string; word: string }[] = [
  { of: 'bots', label: 'Bots', called: 'bots', word: 'Bots' },
  { of: 'protected', label: 'Protected accounts', called: 'protected accounts', word: 'Protected' },
];

/** What your own agents may do with the team. */
export const AGENTS_MAY: ChoiceRow<'agentLinks' | 'agentAsks'>[] = [
  { of: 'agentLinks', label: 'Send teammates links to shared sessions', says: 'As a direct message. It never changes what they can open.', called: 'links from your agents' },
  { of: 'agentAsks', label: 'Ask teammates about a PR', says: 'Questions in their own words, without asking you first unless the account is protected. The PR waits on them until they answer.', called: 'questions from your agents' },
];

/** How much of `of` these options share (sharing.rs `bot_level`, `protected_level`). A team that
 *  shared the two by title only, before each had a level, still does. */
export function levelOf(o: PublishOptions, of: Leveled): ShareLevel {
  // Retire `titlesOnly` here, in `botsAsBefore` and in `inEffect` with the engine's (sharing.rs
  // `bot_level`): once saved sharing from before bots and protected accounts had levels is saved again.
  const level = o[of] ?? (o.titlesOnly ? 'titles' : 'off');
  return !o.activity || (level === 'titles' && !o.titles) ? 'off' : level;
}

/** Its bots are shared by title as they were before they had a level: what they start is listed,
 *  and the bots' own sessions aren't until a level is picked (sharing.rs `list_own_bots`). */
export const botsAsBefore = (o: PublishOptions): boolean => o.bots === undefined && levelOf(o, 'bots') === 'titles';

/** The options as they come to: a choice is on only with the one it's part of, and none are without
 *  the work itself (sharing.rs `PublishOptions::choices`). What's approved is this, so a tick left
 *  under a choice that's off doesn't come on with it later, unseen. A level that was never picked
 *  stays unsaid: said, it would share more than was approved (`botsAsBefore`). */
export function inEffect(o: PublishOptions): PublishOptions {
  const activity = !!o.activity;
  const [titles, conversations] = [activity && !!o.titles, activity && !!o.conversations];
  const levels: Pick<PublishOptions, Leveled> = {};
  for (const { of } of LEVELS) if (activity && o[of]) levels[of] = levelOf(o, of);
  return {
    activity, titles, conversations, files: conversations && !!o.files,
    // What an older Codealong goes by; here, only for a level that was never picked.
    titlesOnly: titles && (levels.bots && levels.protected ? LEVELS.some(({ of }) => levels[of] !== 'off') : !!o.titlesOnly),
    helpers: activity && !!o.helpers, todos: activity && !!o.todos, agentLinks: activity && !!o.agentLinks, agentAsks: activity && !!o.agentAsks,
    ...levels,
  };
}

export const NOTHING = inEffect({ activity: false } as PublishOptions);
/** What starting or joining a team shares (sharing.rs `sessions`). */
export const USUAL = { activity: true, titles: true, conversations: true, helpers: true };

const all = (words: string[]) => (words.length < 2 ? words.join('') : `${words.slice(0, -1).join(', ')} and ${words[words.length - 1]}`);

/** The repositories `next` would share that aren't among what's shared now: a project's pattern
 *  takes in new ones, which wait for you to approve them. None where there's nothing to go by. */
export function newRepos(next: ProjectFeed, shared: ProjectFeed | undefined): string[] {
  if (!shared) return [];
  const has = new Set(shared.worktrees.map((w) => w.repo));
  return [...new Set(next.worktrees.map((w) => w.repo))].filter((r) => !has.has(r));
}

/** What approving `next` changes, in a line; null where it changes nothing. Both are as they come
 *  to (`inEffect`). */
export function changeSaid(was: PublishOptions, next: PublishOptions, repos: string[]): string | null {
  const levels = LEVELS.map(({ of, called }) => ({ of, called, from: levelOf(was, of), to: levelOf(next, of) }));
  const more = (l: (typeof levels)[number]) => {
    if (l.to === 'titles' && l.from === 'off') return `${l.called} by title`;
    if (l.to === 'all' && l.from !== 'all') return `${l.called} in full`;
    return l.of === 'bots' && botsAsBefore(was) && next.bots === 'titles' ? 'your bots’ own sessions by title' : null;
  };
  const changed = (a: PublishOptions, b: PublishOptions) => (r: ChoiceRow<Choice>) => (b[r.of] && !a[r.of] ? r.called : null);
  const said = (words: (string | null)[]) => words.filter((w) => w !== null);
  const on = said([...SEES.map(changed(was, next)), ...levels.map(more), ...AGENTS_MAY.map(changed(was, next))]);
  const off = said([...SEES.map(changed(next, was)), ...levels.map((l) => (l.to === 'off' && l.from !== 'off' ? l.called : null)), ...AGENTS_MAY.map(changed(next, was))]);
  const less = levels.filter((l) => l.from === 'all' && l.to === 'titles').map((l) => l.called);
  if (!next.activity) return was.activity ? 'Stops sharing everything from this computer.' : null;
  if (!was.activity) return on.length ? `Starts sharing your work, with ${all(on)}.` : 'Starts sharing your work.';
  const adds = [...on, ...repos.map((r) => `the ${r.split('/').pop()} repository`)];
  return [adds.length && `Adds ${all(adds)}.`, less.length && `Leaves only titles of ${all(less)}.`, off.length && `Takes away ${all(off)}.`].filter(Boolean).join(' ') || null;
}

/** What a level means, under it. Everything of a protected account is its boundary's to allow
 *  (`share_teams`): `boundaries` are this computer's, and whether each does with this team. */
export function levelSays(o: PublishOptions, of: Leveled, boundaries: NonNullable<TeamView['boundaries']>): string {
  const level = levelOf(o, of);
  const kept = of === 'protected' ? boundaries.filter((b) => !b.shared).map((b) => `“${b.name}”`) : [];
  if (level === 'all' && kept.length) return `${all(kept)} ${kept.length > 1 ? 'stay' : 'stays'} ${o.titles ? 'by title' : 'out'} until you allow this team in Settings › Boundaries.`;
  if (!canShareAll(of, boundaries)) return 'For Everything, allow this team in Settings › Boundaries.';
  if (level === 'titles') return of === 'bots' && botsAsBefore(o) ? 'What they start, not the bots. Pick Titles again to list them too.' : 'Each session’s title, branch and PR. None of them open.';
  if (level === 'off') return of === 'bots' ? 'Your bots’ sessions, and what they start.' : `Sessions on your accounts in ${all(boundaries.map((b) => `“${b.name}”`))}.`;
  return 'Shared as your own sessions are, by the choices above.';
}

/** Everything of `of` can be picked: for protected accounts, once a boundary shares with this team. */
export const canShareAll = (of: Leveled, boundaries: TeamView['boundaries']): boolean => of === 'bots' || !!boundaries?.some((b) => b.shared);

/** Which choices a computer says are on, a word each, for Members. One from before bots and
 *  protected accounts each had a level says the two together, by title. */
export function sharesSaid(c: ShareChoices): { word: string; on: boolean; says: string }[] {
  // Retire once every team peer says `bots` and `protected` (peer/src/sharing.rs `ShareChoices`).
  const before = c.titlesOnly && (c.bots ?? 'off') === 'off' && (c.protected ?? 'off') === 'off';
  return [
    ...SEES.map(({ of, word, label }) => ({ word, on: c[of], says: `${label}: ${c[of] ? 'shared' : 'not shared'}` })),
    ...LEVELS.map(({ of, word, label }) => {
      const level = before ? 'titles' : c[of] ?? 'off';
      return { word: level === 'titles' ? `${word} by title` : word, on: level !== 'off', says: `${label}: ${{ off: 'not shared', titles: 'by title only', all: 'shared' }[level]}` };
    }),
  ];
}

export interface SeenSession {
  session: SharedSession;
  tree: SharedWorktree;
  /** Under the session that started it. */
  helper: boolean;
  /** Where it works isn't said yet by the one it's under. */
  elsewhere: boolean;
}

export interface SeenRepo {
  repo: string;
  sessions: SeenSession[];
  /** Its other worktrees, with no session teammates see: most of them, on a computer that keeps many. */
  rest: SharedWorktree[];
}

/** What's shared, a repository at a time: its sessions, newest first with each one's helpers under
 *  it, then the worktrees that have none. The repositories with sessions lead. */
export function seenRepos(feed: ProjectFeed): SeenRepo[] {
  const repos = new Map<string, { trees: SharedWorktree[]; sessions: Map<string, SeenSession> }>();
  const taken = new Set<string>();
  for (const tree of feed.worktrees) {
    const at = repos.get(tree.repo) ?? { trees: [], sessions: new Map<string, SeenSession>() };
    repos.set(tree.repo, at);
    at.trees.push(tree);
    for (const session of tree.sessions) {
      // One that worked in two worktrees is in both: it's one session.
      if (taken.has(session.id)) continue;
      taken.add(session.id);
      at.sessions.set(session.id, { session, tree, helper: false, elsewhere: true });
    }
  }
  const out = [...repos].map(([repo, { trees, sessions }]) => {
    const newest = [...sessions.values()].sort((a, b) => b.session.at - a.session.at);
    const parentOf = (s: SeenSession) => (s.session.parent && s.session.parent !== s.session.id ? sessions.get(s.session.parent) : undefined);
    const listed = new Set<SeenSession>();
    const place = (s: SeenSession, under?: SeenSession) => {
      if (listed.has(s)) return;
      listed.add(s);
      s.helper = !!under;
      s.elsewhere = s.tree !== under?.tree;
      for (const h of newest) if (parentOf(h) === s) place(h, s);
    };
    for (const s of newest) if (!parentOf(s)) place(s);
    // Two that each say the other started them have nobody to be under.
    for (const s of newest) place(s);
    const used = new Set([...sessions.values()].map((s) => s.tree));
    return { repo, sessions: [...listed], rest: trees.filter((t) => !used.has(t)) };
  });
  return out.sort((a, b) => Number(b.sessions.length > 0) - Number(a.sessions.length > 0));
}

/** How a teammate sees it stand: never as waiting on them (teamlanes.rs `session`). */
export const seenStatus = (status: Status): Status => (status === 'working' || status === 'stopped' ? status : 'idle');
