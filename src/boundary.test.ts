import { describe, expect, it } from 'vitest';

import { autoKeeps, boundaryOf, boundaryOfGroup, boundaryWords, emblemsLabel, outsideMembers, withProjectRenamed } from './boundary';
import type { BoundaryCfg, RoutingCfg, RoutingGroupCfg, SignIn } from './types';

const boundary = (name: string, accounts: string[], overrides: Partial<BoundaryCfg> = {}): BoundaryCfg => ({
  name,
  accounts,
  require_commercial: true,
  ...overrides,
});

const signIn = (account: string, plan: string, commercial: boolean, verified: boolean, note?: string): SignIn => ({
  account,
  email: null,
  organization: null,
  organizationName: null,
  plan,
  commercial,
  verified,
  asOf: 1,
  note,
});

describe('outsideMembers', () => {
  const b = boundary('authorized', ['atlas-work', 'kestrel', 'northwind']);

  it('names each member whose sign-in doesn’t let it in, and why', () => {
    const out = outsideMembers(b, [
      signIn('atlas-work', 'team', true, true),
      signIn('kestrel', 'max', false, true),
      signIn('northwind', 'enterprise', true, false, 'From its files only: offline.'),
    ]);
    expect(out.map((o) => o.account)).toEqual(['kestrel', 'northwind']);
    expect(out[0].why).toBe('kestrel is signed in on a max plan, which isn’t under its provider’s commercial terms, so it’s outside authorized.');
    expect(out[1].why).toContain('hasn’t confirmed it (From its files only: offline)');
  });

  it('says nothing when require_commercial is false, or sign-ins haven’t been read yet', () => {
    expect(outsideMembers({ ...b, require_commercial: false }, [signIn('kestrel', 'max', false, true)])).toEqual([]);
    expect(outsideMembers(b, [])).toEqual([]);
  });
});

describe('boundaryOf and boundaryOfGroup', () => {
  const northwind = boundary('northwind', ['atlas-team', 'kestrel-team', 'orbit-team'], { decisions: 'none' });
  const personal = boundary('personal', ['solo'], { require_commercial: false });
  const all = [northwind, personal];
  const group = (name: string, accounts: string[]): RoutingGroupCfg => ({
    name,
    strategy: 'usage',
    members: accounts.map((account) => ({ account, model: '', effort: '' })),
  });

  it('finds the boundary containing an account or all members of a routing group', () => {
    expect(boundaryOf(all, 'atlas-team')?.name).toBe('northwind');
    expect(boundaryOf(all, 'solo')?.name).toBe('personal');
    expect(boundaryOf(all, 'other')).toBeUndefined();

    expect(boundaryOfGroup(all, group('northwind-claude', ['atlas-team', 'kestrel-team']))?.name).toBe('northwind');
    expect(boundaryOfGroup(all, group('mixed', ['atlas-team', 'solo']))).toBeUndefined();
    expect(boundaryOfGroup(all, group('empty', []))).toBeUndefined();
  });

  // As the engine has it (bots/draft.rs `on_auto_that_keeps_to_a_boundary_so_do_its_words`).
  it('has Auto keep to the boundary its group is named for or wholly inside', () => {
    const routing = { groups: [group('claude', ['atlas-team', 'kestrel-team']), group('mixed', ['atlas-team', 'solo']), group('everyone', []), group('personal', [])] } as unknown as RoutingCfg;
    const keeps = (auto: string, signIns: SignIn[] = []) => autoKeeps({ boundaries: all, routing }, auto, signIns);
    expect(keeps('claude')).toEqual({ boundary: 'northwind', inside: ['atlas-team', 'kestrel-team', 'orbit-team'] });
    expect(keeps('personal')).toEqual({ boundary: 'personal', inside: ['solo'] });
    expect(['mixed', 'everyone', 'gone', ''].map((auto) => keeps(auto))).toEqual([null, null, null, null]);
    // A member signed in on a plan of its own is outside, where Auto won't start one.
    expect(keeps('claude', [signIn('kestrel-team', 'max', false, true)])?.inside).toEqual(['atlas-team', 'orbit-team']);
  });

  it('formats the emblems policy label', () => {
    expect(emblemsLabel(northwind)).toBe('auto');
    expect(emblemsLabel({ ...northwind, emblems: 'emoji' })).toBe('emoji');
    expect(emblemsLabel({ ...northwind, emblems: 'codex-work' })).toBe('codex-work');
  });

  it('prefers a require_commercial boundary when hand-edited boundaries overlap', () => {
    const loose = boundary('loose', ['atlas-team', 'solo'], { require_commercial: false });
    const strict = boundary('strict', ['atlas-team', 'kestrel-team'], { require_commercial: true });
    expect(boundaryOf([loose, strict], 'atlas-team')?.name).toBe('strict');
    expect(boundaryOfGroup([loose, strict], group('g', ['atlas-team', 'solo']))).toBeUndefined();
  });

  it('formats boundary names in prose', () => {
    expect(boundaryWords([])).toBe('');
    expect(boundaryWords(['work'])).toBe('the boundary work');
    expect(boundaryWords(['work', 'client'])).toBe('the boundaries work and client');
    expect(boundaryWords(['work', 'client', 'legal'])).toBe('the boundaries work, client and legal');
  });

  it('carries project renames and removals into boundary share_teams', () => {
    const list = [
      boundary('work', ['atlas-team'], { share_teams: [' Northwind ', 'Atlas'] }),
      boundary('solo', ['kestrel-team'], { share_teams: ['Northwind'] }),
      boundary('other', ['orbit-team']),
    ];
    const renamed = withProjectRenamed(list, 'Northwind', 'Spruce');
    expect(renamed.map((b) => b.share_teams)).toEqual([['Spruce', 'Atlas'], ['Spruce'], undefined]);
    expect(renamed[2]).toBe(list[2]);

    const removed = withProjectRenamed(list, 'Northwind', null);
    expect(removed[0].share_teams).toEqual(['Atlas']);
    expect(removed[1]).not.toHaveProperty('share_teams');
    expect(removed[2]).toBe(list[2]);
  });
});
