// Your accounts on your other Macs, for Settings › Accounts: for each account here, the account on
// each of them with the same subscription and how it stands there, and the accounts only they
// have. Each Mac signs in for itself (a copied sign-in renews itself out from under the other
// copy), so what goes between them is who each account is signed in as (`Usage.signedInAs`, from
// their usage feeds) and never the sign-in. Two accounts are the same subscription when both say
// who they're signed in as and it's the same person in the same organization, whatever each Mac
// calls them; where either can't say (a harness that doesn't record it, a Mac of an older build),
// when they have the same name. An account's usage says it wants signing in (`needsSignIn`), and
// says who it's signed in as or brings numbers only with a sign-in; anything else (still reading,
// a harness with no limits to read) leaves its sign-in unknown, which is said as such.

import type { DevicesView, DeviceView, Usage } from './types';

/** An account as matched: its name, its harness and who it's signed in as. */
export type AccountKey = Pick<Usage, 'account' | 'harness' | 'signedInAs'>;

/** How `a` and `b` are the same subscription, if they are: by who they're signed in as, or by
 *  name where either can't say (the file's header says when). */
export function matchOf(a: AccountKey, b: AccountKey): 'sign-in' | 'name' | null {
  if (a.harness !== b.harness) return null;
  const x = a.signedInAs;
  const y = b.signedInAs;
  if (x?.email && y?.email) {
    const sameOrg = !x.organization || !y.organization || x.organization === y.organization;
    return x.email.toLowerCase() === y.email.toLowerCase() && sameOrg ? 'sign-in' : null;
  }
  return a.account === b.account ? 'name' : null;
}

/** Whether `a` and `b` are the same subscription. */
export function sameAccount(a: AccountKey, b: AccountKey): boolean {
  return matchOf(a, b) !== null;
}

/** The account in `list` that's the same subscription as `mine`: one signed in as the same person
 *  before one that only has its name. */
export function sameIn<T extends AccountKey>(mine: AccountKey, list: T[]): T | null {
  return list.find((u) => matchOf(mine, u) === 'sign-in') ?? list.find((u) => matchOf(mine, u) === 'name') ?? null;
}

/** Whether an account's usage says it's signed in: true or false, or null where it can't say
 *  (the file's header says when). The same rule as codealong-peer's `Usage::signed_in`. */
export function signedIn(u: Pick<Usage, 'needsSignIn' | 'signedInAs' | 'meters' | 'error' | 'loading'>): boolean | null {
  if (u.needsSignIn) return false;
  if (u.signedInAs?.email || u.signedInAs?.organization) return true;
  if (!u.loading && !u.error && u.meters.length > 0) return true;
  return null;
}

/** Your other Macs whose accounts Settings shows: the linked ones with boards of their own, while
 *  Devices is on. Phones keep no accounts. */
export function accountMacs(view: DevicesView | null | undefined): DeviceView[] {
  return view?.enabled ? view.devices : [];
}

/** An account here on one of your other Macs: the one with the same subscription there, or null
 *  where it has none. */
export interface There {
  device: DeviceView;
  account: Usage | null;
}

/** `mine` on each of `macs`, in their order. */
export function onMacs(mine: AccountKey, macs: DeviceView[]): There[] {
  return macs.map((device) => ({ device, account: sameIn(mine, device.usage) }));
}

/** How an account stands on another Mac, in a few words, and whether that's as it should be:
 *  `ok` false says it wants you there. */
export function thereWords(mine: string, there: Usage | null): { words: string; ok: boolean | null } {
  if (!there) return { words: 'Not added', ok: null };
  const called = there.account === mine ? '' : `, as ${there.account}`;
  const signed = signedIn(there);
  if (signed === false) return { words: `Not signed in${called}`, ok: false };
  if (signed === null) return { words: `Added${called}`, ok: null };
  return { words: `Signed in${called}`, ok: true };
}

/** An account your other Macs have and no account here is, with the Macs that have it. */
export interface Elsewhere {
  account: Usage;
  macs: DeviceView[];
}

/** The accounts `macs` have that none of `here` is: each subscription once, as the first Mac that
 *  has it has it. Those that say who they're signed in as come first, a row for each person and
 *  organization; then each that can't say joins the one row with its name, or is a row of its own
 *  where none or several have it (two people's `work`), so the rows are the same whatever order
 *  the Macs come in. */
export function onlyElsewhere(here: AccountKey[], macs: DeviceView[]): Elsewhere[] {
  const theirs = macs.flatMap((device) => device.usage.filter((u) => !here.some((h) => sameAccount(h, u))).map((u) => ({ device, u })));
  const says = (u: AccountKey) => !!u.signedInAs?.email;
  const out: Elsewhere[] = [];
  const join = (row: Elsewhere | undefined, device: DeviceView, u: Usage) => {
    if (!row) out.push({ account: u, macs: [device] });
    else if (!row.macs.includes(device)) row.macs.push(device);
  };
  for (const { device, u } of theirs.filter((t) => says(t.u))) join(out.find((e) => matchOf(e.account, u) === 'sign-in'), device, u);
  for (const { device, u } of theirs.filter((t) => !says(t.u))) {
    const named = out.filter((e) => matchOf(e.account, u) === 'name');
    const nameOnly = named.filter((e) => !says(e.account));
    join(named.length === 1 ? named[0] : nameOnly.length === 1 ? nameOnly[0] : undefined, device, u);
  }
  return out;
}

/** What the list of accounts only your other Macs have says of one: how it stands there, then
 *  that this Mac signs in to it separately. */
export function elsewhereNote(u: Pick<Usage, 'needsSignIn' | 'signedInAs' | 'meters' | 'error' | 'loading'>): string {
  const who = signedInWords(u);
  const signed = signedIn(u);
  let stands = '';
  if (signed === true) stands = who ? `Signed in as ${who}. ` : 'Signed in there. ';
  if (signed === false) stands = `Not signed in there${who ? `, last as ${who}` : ''}. `;
  return `${stands}This Mac signs in to it separately.`;
}

/** Who an account is signed in as, as its card says: the email, else the organization's name
 *  (the plan beside it tells a team's from a personal one, whose name Claude makes of the email);
 *  null when it doesn't say. */
export function signedInWords(u: Pick<Usage, 'signedInAs'>): string | null {
  return u.signedInAs?.email ?? u.signedInAs?.organizationName ?? null;
}
