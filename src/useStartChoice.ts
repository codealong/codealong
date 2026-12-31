// The quick panel's choice of how a new session starts: the account (or Auto) and model picked in
// its agent menu, the effort under them, the place it opens in and whether it gets a new
// worktree. What's offered comes from where each account can start (`options`) and their usage;
// what the picks come to is start.ts `startChoice`. And the repo it starts in with none picked.

import { useMemo, useState, type RefObject } from 'react';
import type { RepoChoice } from './quick';
import { agentId, agentOptions, autoGroupIn, autoPick, effortStep, initialChoice, OWN_EFFORT, parseAgent, placeTakesModel, settledPlace, startChoice, withLists } from './start';
import type { Lane, StartOptions, StartPlace, Usage } from './types';

/** What a box opens picked already: what isn't said is as it would be with nothing picked. */
export interface StartsFrom {
  laneId?: string | null;
  /** The machine, by its short id; the worktree's where it's unsaid. */
  device?: string | null;
  agent?: string | null;
  effort?: string | null;
  place?: StartPlace | null;
  newWorktree?: boolean;
  incognito?: boolean;
}

/** What's picked, with its setters. The quick panel keeps these from one open to the next only
 *  when an open says to, so it sets them back itself. */
export function useStartPicks(from: StartsFrom = {}) {
  // The agent menu's choice; null is the first it offers, Auto where there's one.
  const [agent, setAgent] = useState<string | null>(from.agent ?? null);
  // `--effort` for the agent chosen; null is the account's own.
  const [effort, setEffort] = useState<string | null>(from.effort ?? null);
  // A local app is a one-start choice in the quick panel, never a StartPlace on the wire.
  const [destination, setPlace] = useState<StartPlace | { app: string } | null>(from.place ?? null);
  const place = typeof destination === 'string' ? destination : null;
  const appName = destination && typeof destination === 'object' ? destination.app : null;
  const [newWorktree, setNewWorktree] = useState(from.newWorktree ?? false);
  // Kept apart from your other sessions, for this start alone.
  const [incognito, setIncognito] = useState(from.incognito ?? false);
  return { agent, setAgent, effort, setEffort, place, appName, setPlace, newWorktree, setNewWorktree, incognito, setIncognito };
}

/** The repo a start goes in by default, held where the panel opened: which project and machine it was
 *  the default of (`scope`), and its key. */
export type HeldRepo = { scope: string; key: string } | null;

/** The repo a start goes in with none picked: the first of `repos`, held in `held` until an open that
 *  starts afresh lets go of it (useQuickOpen.ts) or the panel comes to list another project's or
 *  machine's (`scope`). The first is where a worktree was last active, so agents at work in several
 *  repos moved the start from one to another under what you were writing. */
export function useDefaultRepo(repos: RepoChoice[], scope: string, held: RefObject<HeldRepo>): RepoChoice | undefined {
  const was = held.current?.scope === scope ? held.current.key : null;
  const repo = repos.find((r) => r.key === was) ?? repos[0];
  if (repo) held.current = { scope, key: repo.key };
  return repo;
}

/** What the picks come to among what `options` offers, and the agent menu's and places' steps.
 *  Auto starts from the group `project`, the one the start goes in, has for it (`autoGroupIn`). */
export function useStartChoice(picks: ReturnType<typeof useStartPicks>, options: StartOptions | null, usage: Usage[], now: number, lanes: Lane[] = [], project: string | null = null) {
  const { agent, setAgent, effort, setEffort, place, setPlace, newWorktree } = picks;

  const accounts = useMemo(() => (options ? withLists(options) : []), [options]);
  const groups = useMemo(() => options?.groups ?? [], [options]);
  const autoName = autoGroupIn(options, project);
  const autoGroup = useMemo(() => (autoName ? (groups.find((g) => g.name === autoName) ?? null) : null), [autoName, groups]);
  // Every account's models, for saying one by its name; each account lists its own.
  const models = useMemo(() => accounts.flatMap((a) => a.models ?? []).filter((m, i, all) => all.findIndex((x) => x.id === m.id) === i), [accounts]);
  // The effort levels the agent menu offers for an account that lists none of its own: those of the
  // first that does. The chosen account's own are `chosen.efforts`.
  const anyEfforts = useMemo(() => accounts.find((a) => (a.efforts?.length ?? 0) > 0)?.efforts ?? [], [accounts]);
  // Auto follows usage while the panel is up, and resolves when you start.
  const pick = useMemo(() => autoPick(accounts, usage, now, null, autoGroup, lanes), [accounts, usage, now, autoGroup, lanes]);
  const agents = useMemo(() => agentOptions(accounts, models, pick, groups, usage, now, lanes), [accounts, models, pick, groups, usage, now, lanes]);
  const first = useMemo(() => initialChoice(accounts, pick, undefined, groups, usage, now, lanes), [accounts, pick, groups, usage, now, lanes]);
  const chosen = startChoice(accounts, models, anyEfforts, usage, pick, agents, first, { agent, effort, place, newWorktree, inApp: !!picks.appName }, () => undefined, groups, now, lanes);
  const { choice, chosenModel } = chosen;

  /** Picks a line of the agent menu. A model is asked for on the command line or of Codealong's
   *  adapter, so a place picked that takes one stays; else it opens where the account's settings
   *  say, among the places that take one (`startChoice`), Background too. */
  const pickAgent = (id: string) => {
    const { choice: c, model } = parseAgent(id);
    setAgent(id);
    const settled = c ? settledPlace(c, accounts, pick, groups, usage, now, lanes) : null;
    // Keep a selected app even while moving to an account it doesn't take. The start
    // row explains which accounts work instead of silently switching destinations.
    setPlace((p) => (p && (typeof p === 'object' || (model && placeTakesModel(p))) ? p : settled));
  };

  /** Picks where it opens. The apps choose their model: an account on a model becomes the account
   *  on its default. */
  const pickPlace = (p: StartPlace) => {
    setPlace(p);
    if (!placeTakesModel(p) && choice && chosenModel) setAgent(agentId(choice, null, groups));
  };

  // The effort under the agent menu's models: a setting for whichever is chosen, so it stays
  // while you look through them, among the chosen account's levels. It goes to a harness that
  // takes one, and not to Haiku. From the effort as it is, not as last drawn: a held key can
  // repeat before the menu redraws.
  // Default, picked or stepped to, is the account's own, over a group member's (`OWN_EFFORT`).
  const stepEffort = (delta: -1 | 1) => setEffort((e) => effortStep(chosen.efforts, e === OWN_EFFORT ? null : (e ?? chosen.effortShown), delta) ?? OWN_EFFORT);
  const pickEffort = (e: string | null) => setEffort(e ?? OWN_EFFORT);

  return { ...chosen, accounts, groups, models, pick, agents, first, pickAgent, pickPlace, stepEffort, pickEffort };
}
