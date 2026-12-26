import { describe, expect, it } from 'vitest';
import { closeToLimit, earlyNote, expiresSoon, expiringNote, expiringTitle, expiryPhrase, held, heldNote, holds, offered, resetNews, resetsTitle, usable, usedLately, usedNote } from './resets';
import * as fx from './testing/fixtures';
import type { Meter, Resets, Severity } from './types';

const NOW = Date.UTC(2026, 10, 18, 20, 0);
const DAY = 24 * 60 * 60 * 1000;

function resets(available: number, expires: (number | null)[], title: string | null = 'Full reset'): Resets {
  const credits = expires.map((at, i) => ({ id: `c${i}`, title, description: null, grantedAt: null, expiresAt: at }));
  return { account: 'codex', available, credits, canUse: true, note: null, asOf: NOW };
}

function meter(percent: number, severity: Severity = 'normal'): Meter {
  return { key: 'week', label: 'Week', window: 'Weekly', percent, resetsAt: null, severity, model: null };
}

describe('limit resets', () => {
  it('marks an account holding one, and offers to use only one it can name', () => {
    expect(holds(resets(3, [NOW + DAY]))).toBe(true);
    expect(holds(resets(0, []))).toBe(false);
    expect(holds(undefined)).toBe(false);
    expect(usable(resets(3, [NOW + DAY]))).toBe(true);
    // Only counted: marked, its card says why it can't be used from here.
    expect(holds(resets(2, []))).toBe(true);
    expect(usable(resets(2, []))).toBe(false);
    expect(usable({ ...resets(1, [null]), canUse: false })).toBe(false);
  });

  it('counts them', () => {
    expect(resetsTitle(resets(3, []))).toBe('3 limit resets');
    expect(resetsTitle(resets(1, []))).toBe('1 limit reset');
  });

  it('says what they are and when the first runs out', () => {
    expect(heldNote(resets(3, [NOW + 12 * DAY, NOW + 13 * DAY, null]), NOW)).toBe('Full resets · the first expires Nov 30');
    expect(heldNote(resets(1, [NOW + 5 * 60 * 60 * 1000]), NOW)).toBe('Full reset · expires in 5h');
    expect(heldNote(resets(2, [null, null]), NOW)).toBe('Full resets');
    // Only the count known, or titles that differ: what a reset does, in general.
    expect(heldNote(resets(2, []), NOW)).toBe('Each puts the plan’s limits back to empty');
    expect(heldNote({ ...resets(2, [null]), credits: [{ id: 'a', title: 'Full reset', description: null, grantedAt: null, expiresAt: null }, { id: 'b', title: 'Weekly reset', description: null, grantedAt: null, expiresAt: NOW + 2 * DAY }] }, NOW)).toBe('The first expires Nov 20');
  });

  it('says when one expires', () => {
    expect(expiryPhrase(NOW - 1, NOW)).toBe('now');
    expect(expiryPhrase(NOW + 90 * 60 * 1000, NOW)).toBe('in 1h 30m');
    expect(expiryPhrase(NOW + 12 * DAY, NOW)).toBe('Nov 30');
  });

  it('warns that a reset would free little while the limits are far from full', () => {
    expect(earlyNote([meter(6)])).toBe('Its fullest limit is at 6%, so a reset now would free little.');
    expect(earlyNote([meter(6), meter(93)])).toBeNull();
    expect(earlyNote([])).toBeNull();
  });

  it('offers resets only when signed in, holding some, and close to a limit', () => {
    expect(closeToLimit([])).toBe(false);
    expect(closeToLimit([meter(8), meter(74.9)])).toBe(false);
    expect(closeToLimit([meter(75)])).toBe(true);
    expect(closeToLimit([meter(8), meter(70, 'warning')])).toBe(true);
    expect(closeToLimit([meter(60, 'critical')])).toBe(true);

    const held = [resets(3, [NOW + 2 * DAY])];
    const codex = (meters: Meter[], needsSignIn = false) => fx.usage({ account: 'codex', meters, needsSignIn });
    expect(offered(held, codex([meter(8)]), NOW)).toBeUndefined();
    expect(offered(held, codex([]), NOW)).toBeUndefined();
    expect(offered(held, codex([meter(74.9)]), NOW)).toBeUndefined();
    expect(offered(held, codex([meter(75)]), NOW)).toEqual(held[0]);
    expect(offered(held, codex([meter(70, 'warning')]), NOW)).toEqual(held[0]);
    expect(offered(held, codex([meter(94, 'critical')]), NOW)).toEqual(held[0]);
    expect(offered(held, codex([meter(94, 'critical')], true), NOW)).toBeUndefined();
    expect(offered([resets(0, [])], codex([meter(94, 'critical')]), NOW)).toBeUndefined();
    expect(offered(undefined, codex([meter(94, 'critical')]), NOW)).toBeUndefined();
  });

  it('lists resets in the card whenever it holds some and is signed in, close to a limit or not', () => {
    const list = [resets(1, [NOW + DAY])];
    const codex = (meters: Meter[], needsSignIn = false) => fx.usage({ account: 'codex', meters, needsSignIn });
    expect(held(list, codex([meter(8)]))).toEqual(list[0]);
    expect(held(list, codex([]))).toEqual(list[0]);
    expect(held(list, codex([meter(94, 'critical')]))).toEqual(list[0]);
    // Only counted, it's listed too, with why it can't be used from here.
    expect(held([resets(2, [])], codex([meter(8)]))).toEqual(resets(2, []));
    expect(held(list, codex([meter(8)], true))).toBeUndefined();
    expect(held([resets(0, [])], codex([meter(8)]))).toBeUndefined();
    expect(held(list, fx.usage({ account: 'codex-work', meters: [meter(8)] }))).toBeUndefined();
    expect(held(undefined, codex([meter(8)]))).toBeUndefined();
  });

  const HOUR = DAY / 24;
  const codex = (percent: number, over = {}) => fx.usage({ account: 'codex', meters: [meter(percent)], ...over });
  /** One expiring in 5h that Codealong uses an hour before. */
  const going = (over: Partial<Resets> = {}): Resets => ({ ...resets(1, [NOW + 5 * HOUR]), usesAt: NOW + 4 * HOUR, ...over });

  it('offers one a day before it expires, however far along the limits are', () => {
    expect(expiresSoon(going(), NOW)?.id).toBe('c0');
    expect(expiresSoon(resets(1, [NOW + DAY + 1]), NOW)).toBeUndefined();
    expect(expiresSoon(resets(1, [NOW]), NOW)).toBeUndefined();
    expect(expiresSoon(resets(1, [null]), NOW)).toBeUndefined();
    expect(expiresSoon({ ...going(), canUse: false }, NOW)).toBeUndefined();
    expect(offered([going()], codex(8), NOW)).toEqual(going());
    expect(offered([going()], codex(8, { needsSignIn: true }), NOW)).toBeUndefined();
  });

  it('says when Codealong uses it, or why it won’t', () => {
    const [credit] = going().credits;
    expect(expiringTitle(going(), credit, NOW)).toBe('Limit reset expires in 5h');
    expect(expiringTitle(going({ available: 3 }), credit, NOW)).toBe('1 of 3 limit resets expires in 5h');
    expect(expiringNote(going(), [meter(21)], NOW)).toBe('Codealong uses it in 4h, so it isn’t lost: codex’s limits go back to empty.');
    const late = NOW + 4 * HOUR;
    expect(expiringNote(going(), [meter(21)], late)).toBe('Codealong is using it, so it isn’t lost: codex’s limits go back to empty.');
    expect(expiringNote(going(), [meter(0.4)], late)).toBe('Nothing of codex’s limits is used, so there’s nothing to reset. Codealong uses it if that changes before then.');
    expect(expiringNote(going({ usesAt: null, letExpire: true }), [meter(21)], NOW)).toBe('You said to let it expire.');
    expect(expiringNote(going({ usesAt: null }), [meter(21)], NOW)).toBe('It’s lost unless you use it before then.');
  });

  it('says for a day that Codealong used one', () => {
    const used = { credit: 'gone', title: 'Full reset', at: NOW - 2 * HOUR };
    const spent = [{ ...resets(0, []), used }];
    expect(usedLately(spent, codex(0), NOW)).toEqual(used);
    expect(usedLately(spent, codex(0), NOW + DAY)).toBeUndefined();
    expect(usedLately([resets(0, [])], codex(0), NOW)).toBeUndefined();
    expect(usedNote('codex', used, NOW)).toBe('Used 2h ago, before it expired. codex’s limits went back to empty.');
  });

  it('has news once for each: about to be used, then used', () => {
    const seen = (list: Resets[], ids: string[] = []) => resetNews(list, [codex(21)], NOW, ids);
    expect(seen([going()])).toEqual({ ids: ['expiring:c0'], account: 'codex' });
    expect(seen([going()], ['expiring:c0'])).toBeUndefined();
    const used = { credit: 'c0', title: null, at: NOW - HOUR };
    expect(seen([{ ...resets(0, []), used }], ['expiring:c0'])).toEqual({ ids: ['used:c0'], account: 'codex' });
    // Nothing is going to happen by itself: nothing opens by itself.
    expect(seen([going({ usesAt: null, letExpire: true })])).toBeUndefined();
    expect(seen([going({ usesAt: null })])).toBeUndefined();
    expect(seen([{ ...resets(1, [NOW + 3 * DAY]), usesAt: NOW + 3 * DAY - HOUR }])).toBeUndefined();
  });
});
