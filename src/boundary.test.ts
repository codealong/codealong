import { describe, expect, it } from 'vitest';

import { boundaryOf, outerOf, outsideMembers } from './boundary';
import type { RoutingGroupCfg, SignIn } from './types';

const group: RoutingGroupCfg = { name: 'authorized', strategy: 'usage', boundary: true, members: [{ account: 'atlas-work' }, { account: 'kestrel' }, { account: 'northwind' }] };
const signIn = (account: string, plan: string, commercial: boolean, verified: boolean, note?: string): SignIn => ({ account, email: null, organization: null, organizationName: null, plan, commercial, verified, asOf: 1, note });

describe('outsideMembers', () => {
  it('names each member whose sign-in doesn’t let it in, and why', () => {
    const out = outsideMembers(group, [signIn('atlas-work', 'team', true, true), signIn('kestrel', 'max', false, true), signIn('northwind', 'enterprise', true, false, 'From its files only: offline.')]);
    expect(out.map((o) => o.account)).toEqual(['kestrel', 'northwind']);
    expect(out[0].why).toBe('kestrel is signed in on a max plan, which isn’t under its provider’s commercial terms, so it’s outside authorized.');
    expect(out[1].why).toContain('hasn’t confirmed it (From its files only: offline)');
  });

  it('says nothing of a group that isn’t a boundary, or a sign-in not read yet', () => {
    expect(outsideMembers({ ...group, boundary: false }, [signIn('kestrel', 'max', false, true)])).toEqual([]);
    expect(outsideMembers(group, [])).toEqual([]);
  });
});

describe('boundaryOf and outerOf', () => {
  const boundary = (name: string, accounts: string[], decisions?: string): RoutingGroupCfg => ({ name, strategy: 'usage', boundary: true, members: accounts.map((account) => ({ account })), decisions });
  const outer = boundary('northwind', ['atlas-team', 'kestrel-team', 'orbit-team'], 'none');
  const inner = boundary('northwind-claude', ['kestrel-team', 'atlas-team']);

  it('give the outer one, whichever is written first, as boundary.rs does', () => {
    for (const groups of [[outer, inner], [inner, outer]]) {
      for (const account of ['atlas-team', 'kestrel-team', 'orbit-team']) expect(boundaryOf(groups, account)?.name).toBe('northwind');
      expect(boundaryOf(groups, 'solo')).toBeUndefined();
      expect(outerOf(groups, inner)?.name).toBe('northwind');
      expect(outerOf(groups, outer)).toBeUndefined();
    }
    const deep = boundary('northwind-atlas', ['atlas-team']);
    expect(outerOf([deep, inner, outer], deep)?.name).toBe('northwind');
    expect(outerOf([outer, { ...inner, boundary: false }], { ...inner, boundary: false })).toBeUndefined();
  });

  it('take the first listed of two with the same members', () => {
    const again = { ...outer, name: 'northwind-too', decisions: undefined };
    expect(boundaryOf([again, outer], 'atlas-team')?.name).toBe('northwind-too');
    expect(outerOf([again, outer], outer)?.name).toBe('northwind-too');
    expect(outerOf([again, outer], again)).toBeUndefined();
  });
});
