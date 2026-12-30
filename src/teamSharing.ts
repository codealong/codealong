// What this computer shares with a project's team, for Team settings › Sharing (ui/TeamSharing.tsx):
// the choices and what each goes with, what changing some comes to, in words, and the work they
// share as a teammate sees it.

import type { ProjectFeed, PublishOptions, ShareChoices, SharedSession, SharedWorktree, Status } from './types';

export type Choice = keyof PublishOptions;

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
export const SEES: (ChoiceRow<Exclude<keyof ShareChoices, 'activity'>> & { word: string })[] = [
  { of: 'titles', label: 'Session titles and emblems', called: 'titles', word: 'Titles' },
  { of: 'titlesOnly', under: 'titles', label: 'Bots’ work and protected accounts, by title only', says: 'So teammates can tell when they’re on the same work. These conversations never open.', called: 'bots’ work by title', word: 'Bots’ work' },
  { of: 'conversations', label: 'Conversations', says: 'Prompts and replies, from earlier turns too. They can hold code or secrets, and people can keep copies.', called: 'conversations', word: 'Conversations' },
  { of: 'files', under: 'conversations', label: 'Pictures and files', says: 'The pictures prompts and replies show, and the files agents hand you. No others leave this computer.', called: 'files', word: 'Files' },
  { of: 'helpers', label: 'Helpers', says: 'The sessions your shared sessions start.', called: 'helpers', word: 'Helpers' },
  { of: 'todos', label: 'Todos', says: 'This project’s, linked to a session or not, and whether each is done.', called: 'todos', word: 'Todos' },
];

/** What your own agents may do with the team. */
export const AGENTS_MAY: ChoiceRow<'agentLinks' | 'agentAsks'>[] = [
  { of: 'agentLinks', label: 'Send teammates links to shared sessions', says: 'As a direct message. It never changes what they can open.', called: 'links from your agents' },
  { of: 'agentAsks', label: 'Ask teammates about a PR', says: 'Questions in their own words, without asking you first unless the account is protected. The PR waits on them until they answer.', called: 'questions from your agents' },
];

/** The options as they come to: a choice is on only with the one it's part of, and none are without
 *  the work itself (sharing.rs `PublishOptions::choices`). What's approved is this, so a tick left
 *  under a choice that's off doesn't come on with it later, unseen. */
export function inEffect(o: PublishOptions): PublishOptions {
  const activity = !!o.activity;
  const [titles, conversations] = [activity && !!o.titles, activity && !!o.conversations];
  return {
    activity, titles, titlesOnly: titles && !!o.titlesOnly, conversations, files: conversations && !!o.files,
    helpers: activity && !!o.helpers, todos: activity && !!o.todos, agentLinks: activity && !!o.agentLinks, agentAsks: activity && !!o.agentAsks,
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
  const rows = [...SEES, ...AGENTS_MAY];
  const on = rows.filter((r) => next[r.of] && !was[r.of]).map((r) => r.called);
  const off = rows.filter((r) => was[r.of] && !next[r.of]).map((r) => r.called);
  if (!next.activity) return was.activity ? 'Stops sharing everything from this computer.' : null;
  if (!was.activity) return on.length ? `Starts sharing your work, with ${all(on)}.` : 'Starts sharing your work.';
  const adds = [...on, ...repos.map((r) => `the ${r.split('/').pop()} repository`)];
  return [adds.length && `Adds ${all(adds)}.`, off.length && `Takes away ${all(off)}.`].filter(Boolean).join(' ') || null;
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
