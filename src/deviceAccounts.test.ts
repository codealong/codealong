import { describe, expect, it } from 'vitest';
import { accountMacs, elsewhereNote, onlyElsewhere, onMacs, sameAccount, signedIn, signedInWords, thereWords } from './deviceAccounts';
import { deviceView, devicesView, meter, usage } from './testing/fixtures';

const ada = { email: 'ada@example.com', organization: 'org-personal' };

describe('the same account on two Macs', () => {
  it('is the same sign-in, whatever each Mac calls it', () => {
    expect(sameAccount(usage({ account: 'claude', signedInAs: ada }), usage({ account: 'claude-home', signedInAs: { ...ada, email: 'Ada@Example.com' } }))).toBe(true);
  });

  it('is another under the same name when it says another person or organization', () => {
    expect(sameAccount(usage({ account: 'claude', signedInAs: ada }), usage({ account: 'claude', signedInAs: { email: 'bo@example.com' } }))).toBe(false);
    expect(sameAccount(usage({ account: 'claude', signedInAs: ada }), usage({ account: 'claude', signedInAs: { ...ada, organization: 'org-team' } }))).toBe(false);
  });

  it('goes by its name where either can’t say who it is', () => {
    expect(sameAccount(usage({ account: 'agy', harness: 'antigravity' }), usage({ account: 'agy', harness: 'antigravity' }))).toBe(true);
    expect(sameAccount(usage({ account: 'claude', signedInAs: ada }), usage({ account: 'claude' }))).toBe(true);
    expect(sameAccount(usage({ account: 'claude', signedInAs: ada }), usage({ account: 'work' }))).toBe(false);
  });

  it('is never one of another harness', () => {
    expect(sameAccount(usage({ account: 'work', harness: 'claude' }), usage({ account: 'work', harness: 'codex' }))).toBe(false);
  });
});

describe('an account here on your other Macs', () => {
  const studio = deviceView({ key: 'aa', short: 'aa', name: 'Studio', usage: [usage({ account: 'claude-home', signedInAs: ada }), usage({ account: 'work', needsSignIn: true })] });
  const laptop = deviceView({ key: 'bb', short: 'bb', name: 'Laptop', usage: [] });

  it('finds the account with the same subscription on each, or none', () => {
    const there = onMacs(usage({ account: 'claude', signedInAs: ada }), [studio, laptop]);
    expect(there.map((t) => [t.device.name, t.account?.account ?? null])).toEqual([
      ['Studio', 'claude-home'],
      ['Laptop', null],
    ]);
  });

  it('says how it stands there, and what it’s called there when that differs', () => {
    expect(thereWords('claude', usage({ account: 'claude-home', signedInAs: ada }))).toEqual({ words: 'Signed in, as claude-home', ok: true });
    expect(thereWords('work', usage({ account: 'work', needsSignIn: true }))).toEqual({ words: 'Not signed in', ok: false });
    expect(thereWords('work', null)).toEqual({ words: 'Not added', ok: null });
  });

  it('finds the one signed in as the same person before one with only its name', () => {
    const mac = deviceView({ usage: [usage({ account: 'codex', harness: 'codex', needsSignIn: true }), usage({ account: 'work', harness: 'codex', signedInAs: ada })] });
    const [there] = onMacs(usage({ account: 'codex', harness: 'codex', signedInAs: ada }), [mac]);
    expect(there.account?.account).toBe('work');
  });

  it('lists only linked Macs, and none while Devices is off', () => {
    const view = devicesView({ enabled: true, devices: [studio], phones: [deviceView({ kind: 'phone' })] });
    expect(accountMacs(view)).toEqual([studio]);
    expect(accountMacs({ ...view, enabled: false })).toEqual([]);
    expect(accountMacs(null)).toEqual([]);
  });
});

describe('whether an account is signed in, as its usage says', () => {
  it('is when it says who, or brings numbers', () => {
    expect(signedIn(usage({ signedInAs: ada }))).toBe(true);
    expect(signedIn(usage({ meters: [meter()] }))).toBe(true);
  });

  it('isn’t when it wants signing in', () => {
    expect(signedIn(usage({ needsSignIn: true, signedInAs: ada }))).toBe(false);
  });

  it('can’t say while it’s read, nor for a harness with no limits to read, signed in or not', () => {
    expect(signedIn(usage({ loading: true, asOf: null }))).toBeNull();
    // Cursor with no sign-in of its own: no limits, and nothing that says it wants one.
    expect(signedIn(usage({ account: 'cursor', harness: 'cursor', noLimits: true, error: 'Cursor isn’t signed in.' }))).toBeNull();
    expect(thereWords('cursor', usage({ account: 'cursor', harness: 'cursor', noLimits: true, error: 'Cursor isn’t signed in.' }))).toEqual({ words: 'Added', ok: null });
  });
});

describe('accounts only your other Macs have', () => {
  it('are the same rows whatever order the Macs come in, one that can’t say who it is joining only a row it’s sure of', () => {
    const older = deviceView({ key: 'a', name: 'Older', usage: [usage({ account: 'work' })] });
    const adas = deviceView({ key: 'b', name: 'Ada’s', usage: [usage({ account: 'work', signedInAs: ada })] });
    const bos = deviceView({ key: 'c', name: 'Bo’s', usage: [usage({ account: 'work', signedInAs: { email: 'bo@example.com' } })] });
    const rows = (macs: typeof older[]) => onlyElsewhere([], macs).map((e) => `${e.account.signedInAs?.email ?? 'unknown'}: ${e.macs.map((m) => m.name).sort().join(', ')}`).sort();
    expect(rows([older, adas, bos])).toEqual(['ada@example.com: Ada’s', 'bo@example.com: Bo’s', 'unknown: Older']);
    expect(rows([adas, bos, older])).toEqual(rows([older, adas, bos]));
    expect(rows([older, adas])).toEqual(['ada@example.com: Ada’s, Older']);
  });

  it('say an account that wants signing in there isn’t signed in', () => {
    expect(elsewhereNote(usage({ signedInAs: ada }))).toBe('Signed in as ada@example.com. This Mac signs in to it separately.');
    expect(elsewhereNote(usage({ needsSignIn: true, signedInAs: ada }))).toBe('Not signed in there, last as ada@example.com. This Mac signs in to it separately.');
    expect(elsewhereNote(usage({ loading: true }))).toBe('This Mac signs in to it separately.');
  });

  it('lists each subscription once, with every Mac that has it', () => {
    const team = { email: 'ada@corp.com', organization: 'org-corp' };
    const studio = deviceView({ key: 'aa', name: 'Studio', usage: [usage({ account: 'claude', signedInAs: ada }), usage({ account: 'corp', signedInAs: team })] });
    const laptop = deviceView({ key: 'bb', name: 'Laptop', usage: [usage({ account: 'claude-corp', signedInAs: team }), usage({ account: 'codex', harness: 'codex' })] });
    const elsewhere = onlyElsewhere([usage({ account: 'claude', signedInAs: ada })], [studio, laptop]);
    expect(elsewhere.map((e) => [e.account.account, e.macs.map((m) => m.name)])).toEqual([
      ['corp', ['Studio', 'Laptop']],
      ['codex', ['Laptop']],
    ]);
  });
});

it('says who an account is signed in as by its email, else its organization', () => {
  expect(signedInWords(usage({ signedInAs: { ...ada, organizationName: 'ada@example.com’s Organization' } }))).toBe('ada@example.com');
  expect(signedInWords(usage({ signedInAs: { organizationName: 'Corp' } }))).toBe('Corp');
  expect(signedInWords(usage({}))).toBeNull();
});
