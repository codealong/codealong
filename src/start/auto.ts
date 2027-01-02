// Whom Auto or a routing group starts a session on, as the engine ranked its accounts
// (start/groups.rs `note_picks`): nothing here picks. A box that can use only some of the accounts
// (those that offer the skill typed, or can review) takes the first of them in that order. And
// which of an account's limits a model spends, for the meters and words beside an account.

import type { AutoPick, Meter, ProjectCfg, RoutingGroup, StartAccount, StartOptions, Usage } from '../types';

/** An account's name, a routing group's name, or `auto` for Auto. */
export type Choice = string;

export const AUTO: Choice = 'auto';
/** The room below an account's cap that Auto leaves for the sessions already running there, in
 *  percent, where `[routing] buffer` sets no other (start/auto.rs `BUFFER`). */
export const BUFFER = 5;

export function isAuto(c: Choice | null): boolean {
  return c === AUTO;
}

export function isGroup(c: Choice | null, groups: RoutingGroup[] = []): RoutingGroup | undefined {
  return c ? groups.find((g) => g.name === c) : undefined;
}

/** The name of the routing group Auto starts from in `project`: the project's `default`, else
 *  `[routing] auto`'s; empty for Auto's own rule (config.rs `auto_group`). */
export function autoGroupIn(options: StartOptions | null | undefined, project?: string | null): string {
  return (project ? options?.projectDefaults?.[project] : undefined) || options?.autoGroup || '';
}

/** `projects` with those whose Auto starts from group `from` on `to` instead, or on
 *  `[routing] auto`'s once it's gone (null): what renaming or removing a group in Settings ›
 *  Routing does to them. */
export function withGroupRenamed(projects: ProjectCfg[], from: string, to: string | null): ProjectCfg[] {
  return projects.map((p) => {
    if (p.default?.trim() !== from) return p;
    const { default: _gone, ...rest } = p;
    return to ? { ...rest, default: to } : rest;
  });
}

/** Families that have their own weekly limits on Claude plans, as the usage report names them. */
const FAMILIES = ['fable', 'opus', 'sonnet', 'haiku'];

/** The family a model or alias belongs to, which per-model limits are named after. */
export function modelFamily(model: string | null): string | null {
  if (!model) return null;
  const m = model.toLowerCase();
  return FAMILIES.find((f) => m.includes(f)) ?? null;
}

/** The families a limit is for: one, or several joined by ` & ` as Antigravity's `Claude & GPT`
 *  is, lowercased. */
function familiesOf(limitModel: string): string[] {
  return limitModel
    .split(' & ')
    .map((f) => f.trim().toLowerCase())
    .filter(Boolean);
}

/**
 * The limits a session on `model` spends: those for every model, and those for a family its name
 * has. A model whose name has none of Claude's families nor any the account's limits are for
 * (none given and no account default, or `best`) could be any of them, so every limit counts.
 * `opusplan` names Opus, and its Sonnet half has no limit of its own. start/auto.rs's `spends` has
 * the same rule.
 */
export function metersFor(u: Usage, model: string | null): Meter[] {
  const m = model?.toLowerCase() ?? '';
  const named = (limitModel: string) => familiesOf(limitModel).some((f) => m.includes(f));
  if (!FAMILIES.some((f) => m.includes(f)) && !u.meters.some((x) => x.model !== null && named(x.model))) return u.meters;
  return u.meters.filter((x) => x.model === null || named(x.model));
}

/** Whether an account's command line would take `model`: one it lists, and for Claude Code any,
 *  since `--model` takes a model's full name too. The adapters' `offers_model` has the same rule
 *  (Codex's also takes the models its picker hides), which `codealong start --model` goes by. */
export function offersModel(a: StartAccount, model: string): boolean {
  return a.harness === 'claude' || (a.models ?? []).some((m) => m.id === model);
}

export function startable(accounts: StartAccount[]): StartAccount[] {
  return accounts.filter((a) => a.places.length > 0);
}

/** The first of `picks`, in the engine's order, that's among `accounts` and can start a session.
 *  Null when none is. */
function firstOf(picks: readonly AutoPick[] | undefined, accounts: StartAccount[]): AutoPick | null {
  const can = startable(accounts);
  return picks?.find((p) => can.some((a) => a.name === p.account)) ?? null;
}

/** The accounts Auto starts in `project`, in order: the group's it goes by there (`autoGroupIn`),
 *  else its own. */
export function autoPicksIn(options: StartOptions | null | undefined, project?: string | null): AutoPick[] {
  const name = autoGroupIn(options, project);
  const group = name ? options?.groups?.find((g) => g.name === name) : undefined;
  return (group ? group.picks : options?.autoPicks) ?? [];
}

/** The group Auto goes by in `project`, where none of its accounts can start a session now: none of
 *  their sign-ins qualifies for the group's boundary, say. Auto stays what's picked there and starts
 *  nothing (`startChoice`), rather than an account from outside the group. Null where it can start,
 *  or goes by no group. */
export function stoppedGroup(options: StartOptions | null | undefined, project?: string | null): string | null {
  const name = autoGroupIn(options, project);
  const group = name ? options?.groups?.find((g) => g.name === name) : undefined;
  return group && !group.picks?.length ? group.name : null;
}

/** Auto's picks for a start in the project `to` from a box in another, where that start isn't what
 *  the box itself would start on: the box is on Auto (`auto`) and the two go by different groups, or
 *  nothing was picked in it (`picked`) and `to`'s group has nobody who can start now, when the one
 *  account the box came to by itself is no stand-in. Null where the box's own choice goes. */
export function autoPicksThere(options: StartOptions | null | undefined, box: { project?: string | null; auto: boolean; picked: boolean }, to: string): AutoPick[] | null {
  const asked = box.auto || (!box.picked && !!stoppedGroup(options, to));
  return asked && autoGroupIn(options, to) !== autoGroupIn(options, box.project) ? autoPicksIn(options, to) : null;
}

/** The account Auto starts, of `accounts`, given its picks where it starts (`autoPicksIn`); null
 *  where it isn't offered them. */
export function autoPick(accounts: StartAccount[], picks: readonly AutoPick[] | undefined): AutoPick | null {
  return firstOf(picks, accounts);
}

/** The account a routing group starts, of `accounts`, and on which model and effort. */
export function pickFromGroup(group: RoutingGroup, accounts: StartAccount[]): AutoPick | null {
  return firstOf(group.picks, accounts);
}
