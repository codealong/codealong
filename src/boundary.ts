// A boundary group's members whose sign-in doesn't let them in (boundary.rs, signin.rs), in
// words for Settings › Routing: a member counts as in the group only while its provider says its
// sign-in is on a commercial plan. And which boundary group keeps an account's sessions where one
// sits inside another, for what Settings says of the inner one's decision model.

import type { RoutingGroupCfg, SignIn } from './types';

/** Why each member of a boundary group is outside it now, in the group's order; none for a
 *  group that isn't a boundary, or a member whose sign-in hasn't been read yet. */
export function outsideMembers(group: RoutingGroupCfg, signIns: SignIn[]): { account: string; why: string }[] {
  if (!group.boundary) return [];
  return (group.members ?? []).flatMap((m) => {
    const s = signIns.find((x) => x.account === m.account);
    if (!s || (s.commercial && s.verified)) return [];
    const plan = s.plan ? `a ${s.plan} plan` : 'a plan Codealong can’t read';
    const why = !s.commercial
      ? `${m.account} is signed in on ${plan}, which isn’t under its provider’s commercial terms, so it’s outside ${group.name}.`
      : `${m.account}’s files say it’s on ${plan}, but its provider hasn’t confirmed it${s.note ? ` (${s.note.replace(/\.$/, '')})` : ''}, so it’s outside ${group.name} for now.`;
    return [{ account: m.account, why }];
  });
}

const lists = (g: RoutingGroupCfg, account: string) => (g.members ?? []).some((m) => m.account.trim() === account);
const hasAll = (outer: RoutingGroupCfg, inner: RoutingGroupCfg) => (inner.members ?? []).every((m) => lists(outer, m.account.trim()));

/** The boundary group that keeps an account's sessions: of those that list it, the outermost,
 *  which has every other one's members, whatever order they're written in; of two with the same
 *  members, the first listed. A copy of boundary.rs `group_of`, held to the same cases by
 *  boundary.test.ts. */
export function boundaryOf(groups: RoutingGroupCfg[], account: string): RoutingGroupCfg | undefined {
  const listing = groups.filter((g) => g.boundary && lists(g, account));
  return listing.find((g) => listing.every((o) => hasAll(g, o))) ?? listing[0];
}

/** The boundary group `g` sits inside, whose decision model reads its members' sessions; none
 *  for one inside no other, or that isn't a boundary (boundary.rs `outer_of`). */
export function outerOf(groups: RoutingGroupCfg[], g: RoutingGroupCfg): RoutingGroupCfg | undefined {
  const first = g.boundary ? g.members?.[0] : undefined;
  const o = first && boundaryOf(groups, first.account.trim());
  return o && o.name.trim() !== g.name.trim() && hasAll(o, g) ? o : undefined;
}
