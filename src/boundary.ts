// Boundaries (`[[boundaries]]`, boundary.rs): disjoint sets of accounts whose sessions keep what
// they say among themselves. Pure helpers for Settings › Boundaries, Settings › Routing, Settings ›
// Decisions, and the account a bot's page picks (botJobs.ts).

import type { BoundaryCfg, Config, RoutingGroupCfg, SignIn } from './types';

/** Why each member of a commercial boundary is outside it now, in the boundary's account order;
 *  empty when `require_commercial` is off, or for accounts whose sign-in hasn't been read yet. */
export function outsideMembers(boundary: BoundaryCfg, signIns: SignIn[]): { account: string; why: string }[] {
  if (!boundary.require_commercial) return [];
  return (boundary.accounts ?? []).flatMap((raw) => {
    const account = raw.trim();
    const s = signIns.find((x) => x.account === account);
    if (!s || (s.commercial && s.verified)) return [];
    const plan = s.plan ? `a ${s.plan} plan` : 'a plan Codealong can’t read';
    const why = !s.commercial
      ? `${account} is signed in on ${plan}, which isn’t under its provider’s commercial terms, so it’s outside ${boundary.name}.`
      : `${account}’s files say it’s on ${plan}, but its provider hasn’t confirmed it${s.note ? ` (${s.note.replace(/\.$/, '')})` : ''}, so it’s outside ${boundary.name} for now.`;
    return [{ account, why }];
  });
}

const lists = (b: BoundaryCfg, account: string) => (b.accounts ?? []).some((a) => a.trim() === account.trim());

/** The boundary that keeps `account`'s sessions: boundaries are disjoint, so at most one.
 *  If a hand-edited config lists `account` in several, a `require_commercial` boundary wins
 *  so UI checks fail closed (boundary.rs `group_of`). */
export function boundaryOf(boundaries: BoundaryCfg[], account: string): BoundaryCfg | undefined {
  const matches = boundaries.filter((b) => lists(b, account));
  return matches.find((b) => b.require_commercial) ?? matches[0];
}

/** The single boundary every member of routing group `group` belongs to, if `group` lists at
 *  least one member and all of them belong to the same boundary with none straddling another
 *  (boundary.rs `of_group`). */
export function boundaryOfGroup(boundaries: BoundaryCfg[], group: RoutingGroupCfg): BoundaryCfg | undefined {
  const members = group.members ?? [];
  if (members.length === 0) return undefined;
  const first = boundaryOf(boundaries, members[0].account);
  return first && members.every((m) => lists(first, m.account) && boundaries.filter((b) => lists(b, m.account)).length === 1)
    ? first
    : undefined;
}

/** A boundary Auto keeps to, by name, and the accounts inside it now. */
export interface AutoKeeps {
  boundary: string;
  inside: string[];
}

/** The boundary Auto starts everything in where it goes by routing group `autoGroup`, which is one's
 *  name or wholly inside one (the engine's bots/draft.rs `auto_within`); none where it may start
 *  outside any. A member whose sign-in doesn't let it in is outside, and Auto passes it by. */
export function autoKeeps(cfg: Pick<Config, 'boundaries' | 'routing'>, autoGroup: string, signIns: SignIn[]): AutoKeeps | null {
  const name = autoGroup.trim();
  if (!name) return null;
  const boundaries = cfg.boundaries ?? [];
  const group = (cfg.routing?.groups ?? []).find((g) => g.name.trim() === name);
  const b = boundaries.find((x) => x.name.trim() === name) ?? (group && boundaryOfGroup(boundaries, group));
  if (!b) return null;
  const out = outsideMembers(b, signIns).map((o) => o.account);
  return { boundary: b.name.trim(), inside: (b.accounts ?? []).map((a) => a.trim()).filter((a) => !out.includes(a)) };
}

/** Short label for a boundary's `emblems` setting, shown on its card in Settings › Boundaries. */
export function emblemsLabel(boundary: BoundaryCfg): string {
  const v = boundary.emblems?.trim();
  return v || 'auto';
}

/** Names one or more boundary groups in plain prose ("the boundary work", "the boundaries work and client"). */
export function boundaryWords(names: readonly string[]): string {
  if (names.length === 0) return '';
  if (names.length === 1) return `the boundary ${names[0]}`;
  return `the boundaries ${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}`;
}

/** `boundaries` with project `from` renamed to `to` in each boundary's `share_teams`, or dropped
 *  when `to` is null: what renaming or removing a project in Settings › Projects does to them. */
export function withProjectRenamed(boundaries: BoundaryCfg[], from: string, to: string | null): BoundaryCfg[] {
  const fromName = from.trim();
  const toName = to?.trim() || null;
  return boundaries.map((b) => {
    const teams = b.share_teams;
    if (!teams?.some((t) => t.trim() === fromName)) return b;
    const next: string[] = [];
    for (const raw of teams) {
      const t = raw.trim();
      const mapped = t === fromName ? toName : t;
      if (mapped && !next.includes(mapped)) next.push(mapped);
    }
    const { share_teams: _gone, ...rest } = b;
    return next.length > 0 ? { ...rest, share_teams: next } : rest;
  });
}
