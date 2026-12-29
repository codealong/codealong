import { describe, expect, it } from 'vitest';
import { notchRows } from './bar';
import { queueKinds } from './queue';
import { fitLine, kindTone, LIGHTS_ALONE, LINE, lightAt, lightsOf, lineCount, lineGroups, lineTone, lineWidth, lineWords, type LineFit, type LineKind, type LineMeasures } from './queueLine';
import * as fx from './testing/fixtures';
import type { BarItem, BarReview, BarTodo } from './types';

const item = (key: string, group: BarItem['group'], since: number, over: Partial<BarItem> = {}): BarItem => fx.barItem({ key, title: key, group, status: group === 'needs' ? 'needs' : group === 'unread' ? 'unread' : 'working', since, ...over });
const review = (number: number, since: number, merge = false): BarReview => ({ key: `o/r#${number}`, number, title: `PR ${number}`, repo: 'r', repoSlug: 'o/r', url: `https://github.com/o/r/pull/${number}`, project: 'P', requestedBy: 'ana', since, updatedAt: since, ...(merge ? { merge: true } : {}) }) as BarReview;
const todo = (id: string, since: number): BarTodo => ({ id, title: id, project: 'P', callsign: null, due: null, since, order: 0 });

describe('the line of what waits on you', () => {
  const items = [item('n1', 'needs', 20), item('n2', 'needs', 10), item('u1', 'unread', 30), item('w1', 'working', 5)];
  const prs = [review(7, 15), review(8, 25, true)];
  const kinds = (rows: ReturnType<typeof notchRows>) => lineGroups(rows).map((g) => [g.kind, ...g.rows.map((r) => r.key)]);

  it('has each kind in the queue’s order, the longest wait first, without what works or is only ready', () => {
    expect(kinds(notchRows(items, prs, { due: [todo('d1', 3)], ready: [todo('r1', 1)] }))).toEqual([
      ['needs', 'n2', 'n1'],
      ['reviews', 'o/r#7'],
      ['merges', 'o/r#8'],
      ['due', 'todo:d1'],
      ['unread', 'u1'],
    ]);
    expect(kinds(notchRows(items, prs, undefined, queueKinds(['unread', 'merges', 'needs', 'reviews'])))).toEqual([['unread', 'u1'], ['merges', 'o/r#8'], ['needs', 'n2', 'n1'], ['reviews', 'o/r#7']]);
    // The latest first, when the queue is a stack.
    expect(kinds(notchRows(items, [], undefined, undefined, true))[0]).toEqual(['needs', 'n1', 'n2']);
    expect(kinds(notchRows([item('w1', 'working', 5)], []))).toEqual([]);
  });

  it('starts with what’s ahead of the rest, whatever it waits as', () => {
    const raised = { at: 50 };
    const rows = notchRows([...items, item('top', 'unread', 90, { raised }), item('late', 'needs', 95, { raised: { at: 40 } })], prs);
    expect(kinds(rows)[0][0]).toBe('top');
    expect(kinds(rows)[0].slice(1).sort()).toEqual(['late', 'top']);
    expect(kinds(rows)[1]).toEqual(['needs', 'n2', 'n1']);
  });

  it('has the reviews a repo puts first apart from the rest only where something goes between them', () => {
    const first = { ...review(9, 40), first: true } as BarReview;
    // As the queue goes: the first review, then what needs you, then the other one.
    const rows = notchRows(items, [first, ...prs]);
    expect(kinds(rows).slice(0, 3)).toEqual([['firstReviews', 'o/r#9'], ['needs', 'n2', 'n1'], ['reviews', 'o/r#7']]);
    expect(lineGroups(rows).flatMap((g) => g.rows.map((r) => r.key))).toEqual(rows.filter((r) => r.kind !== 'session' || r.item.group !== 'working').map((r) => r.key));
    expect(kindTone(lineGroups(rows)[0])).toBe('reviews');
    expect([1, 2].map((n) => lineWords('firstReviews', n))).toEqual(['review', 'reviews']);
    // With nothing between them, or no others, they're one kind.
    expect(kinds(notchRows([items[3]], [first, ...prs]))).toEqual([['reviews', 'o/r#9', 'o/r#7'], ['merges', 'o/r#8']]);
    expect(kinds(notchRows(items, [first])).slice(0, 2)).toEqual([['reviews', 'o/r#9'], ['needs', 'n2', 'n1']]);
  });

  it('colors each by what it waits as, one that failed red, and a kind as itself', () => {
    const failed = item('bad', 'needs', 1, { status: 'error' });
    const [needs, reviews, merges, due, unread] = lineGroups(notchRows([failed, ...items], prs, { due: [todo('d1', 3)], ready: [] }));
    expect(needs.rows.map(lineTone)).toEqual(['error', 'needs', 'needs']);
    // Three need you: one of them having failed doesn't turn the kind red.
    expect([needs, reviews, merges, due, unread].map(kindTone)).toEqual(['needs', 'reviews', 'merges', 'due', 'unread']);
    expect(lineTone({ kind: 'session', key: 'w1', item: items[3] })).toBe('working');
    const [top] = lineGroups(notchRows([item('top', 'unread', 90, { raised: { at: 50 } })], []));
    expect(kindTone(top)).toBe('unread');
  });

  it('says how many of each', () => {
    expect((['needs', 'reviews', 'merges', 'due', 'unread', 'top'] as LineKind[]).map((k) => `1 ${lineWords(k, 1)}`)).toEqual(['1 needs you', '1 review', '1 to merge', '1 due', '1 your turn', '1 at top']);
    expect((['needs', 'reviews'] as LineKind[]).map((k) => `2 ${lineWords(k, 2)}`)).toEqual(['2 need you', '2 reviews']);
  });

  it('counts everything that waits beside the camera, as the first of it, else what works', () => {
    const groups = lineGroups(notchRows(items, prs));
    expect(lineCount(groups, 4)).toEqual({ tone: 'needs', n: 5, words: '2 need you, 1 review, 1 to merge, 1 your turn', needs: 2 });
    // As the first on the line is colored, which the ring beside the count shows.
    expect(lineCount(lineGroups(notchRows(items, prs, undefined, queueKinds(['merges', 'needs', 'reviews', 'unread']))), 0)?.tone).toBe('merges');
    expect(lineCount(lineGroups(notchRows([item('top', 'unread', 90, { raised: { at: 50 } }), items[0]], [])), 0)).toEqual({ tone: 'unread', n: 2, words: '1 at top, 1 needs you', needs: 1 });
    expect(lineCount([], 3)).toEqual({ tone: 'working', n: 3, words: '3 working', needs: 0 });
    expect(lineCount([], 0)).toBeNull();
  });
});

describe('what of the line fits', () => {
  const row = LINE.row;
  const open = LINE.open;
  const work = open.work!;
  const m = (over: Partial<LineMeasures> = {}): LineMeasures => ({ first: 180, lights: 0, none: 0, ...over });
  const across = m({ first: open.first });
  const all = (shown: number): LineFit => ({ shown, folded: 0 });
  const none = all(0);
  const of = (...kinds: [LineKind, number][]) => kinds.map(([kind, n]) => ({ kind, n }));
  const wide = (kinds: ReturnType<typeof of>, fits: LineFit[], s = open, measured = across, works = none) => lineWidth(kinds, { kinds: fits, works }, s, measured);

  /** What of the kinds fits, with nothing at work. */
  const fold = (kinds: ReturnType<typeof of>, s: typeof row, measured: LineMeasures, room: number) => fitLine(kinds, 0, s, measured, room).kinds;

  it('measures the line as its styles lay it out', () => {
    expect(wide([], [], row, m())).toBe(0);
    // The first named, two more behind it, then a kind of two further back.
    const kinds = of(['needs', 3], ['unread', 2]);
    const both = 180 + 2 * (row.near + row.space) + row.gap + 2 * row.far + row.space;
    expect(wide(kinds, [all(3), all(2)], row, m())).toBe(both);
    // The lights are a gap after the rest, and what's said with nothing waiting is in their place.
    expect(wide(kinds, [all(3), all(2)], row, m({ lights: 40, none: 110 }))).toBe(both + row.gap + 40);
    expect(wide([], [], row, m({ lights: 40, none: 110 }))).toBe(110 + row.gap + 40);
    // A count takes a place, and more than one for a number that needs it.
    const counted = (folded: number) => wide(of(['unread', folded + 1]), [{ shown: 1, folded }]) - open.first - open.space;
    expect([counted(5), counted(12), counted(120)]).toEqual([open.far, 32, 39]);
  });

  it('gives each at work a ring across the notch, clear of where the line fades out after the rest', () => {
    const kinds = of(['needs', 1]);
    expect(wide(kinds, [all(1)], open, across, all(3))).toBe(open.first + 2 * open.gap + 3 * work.side + 2 * work.space);
    expect(wide([], [], open, m({ none: 110 }), all(1))).toBe(110 + open.gap + work.side);
    // The floating bar's are lights, measured as they're drawn.
    expect(wide(kinds, [all(1)], row, m(), all(3))).toBe(180);
  });

  it('shows a few of each on the floating bar, the last place counting the rest', () => {
    expect(fold(of(['needs', 4], ['reviews', 3], ['unread', 12]), row, m(), 5000)).toEqual([all(4), all(3), { shown: 2, folded: 10 }]);
    expect(fold(of(['needs', 9], ['top', 5]), row, m(), 5000)).toEqual([{ shown: 3, folded: 6 }, { shown: 3, folded: 2 }]);
  });

  it('shows all there’s room for across the notch, folding the longest kind first, the furthest back of two as long', () => {
    const kinds = of(['needs', 5], ['unread', 9]);
    expect(fold(kinds, open, across, 5000)).toEqual([all(5), all(9)]);
    const at = (needs: LineFit, unread: LineFit) => wide(kinds, [needs, unread]);
    // Your turn has more, so it folds down to as many as need you, and then before them.
    expect(fold(kinds, open, across, at(all(5), { shown: 4, folded: 5 }))).toEqual([all(5), { shown: 4, folded: 5 }]);
    expect(fold(kinds, open, across, at(all(5), { shown: 4, folded: 5 }) - 1)).toEqual([all(5), { shown: 3, folded: 6 }]);
    expect(fold(kinds, open, across, at(all(5), { shown: 3, folded: 6 }) - 1)).toEqual([{ shown: 3, folded: 2 }, { shown: 3, folded: 6 }]);
  });

  it('folds what’s at work before anything that waits on you, down to a count of it', () => {
    const kinds = of(['needs', 3], ['unread', 11]);
    const waits = wide(kinds, [all(3), all(11)]);
    const count = 2 * open.gap + 25;
    expect(fitLine(kinds, 26, open, across, 5000)).toEqual({ kinds: [all(3), all(11)], works: all(26) });
    // The open notch's room at its usual width (bar.ts `notchLineRoom`).
    const usual = fitLine(kinds, 26, open, across, 661);
    expect(usual.kinds).toEqual([all(3), all(11)]);
    expect([usual.works.shown > 0, usual.works.shown + usual.works.folded]).toEqual([true, 26]);
    expect(fitLine(kinds, 26, open, across, waits + count)).toEqual({ kinds: [all(3), all(11)], works: { shown: 0, folded: 26 } });
    expect(fitLine(kinds, 26, open, across, waits + count - 1)).toEqual({ kinds: [all(3), { shown: 9, folded: 2 }], works: { shown: 0, folded: 26 } });
  });

  it('never folds the first of all, and comes down to a count of every other kind', () => {
    const kinds = of(['needs', 9], ['reviews', 1], ['due', 4], ['unread', 30]);
    expect(fold(kinds, open, across, 0)).toEqual([{ shown: 1, folded: 8 }, all(1), { shown: 0, folded: 4 }, { shown: 0, folded: 30 }]);
    expect(fold(of(['needs', 1], ['unread', 2]), row, m(), 0)).toEqual([all(1), { shown: 0, folded: 2 }]);
  });

  it('fits a busy board across the notch and on the floating bar with everything beside it', () => {
    const busy = of(['top', 2], ['needs', 14], ['reviews', 6], ['merges', 3], ['due', 4], ['unread', 25]);
    expect(lineWidth(busy, fitLine(busy, 40, open, across, 661), open, across)).toBeLessThanOrEqual(661);
    // 1,100 for the bar, less its mark, the widest project button, a session hearing and the counts.
    const beside = 5 + 24 + 180 + 180 + 150 + 5 + 8 * 5;
    const floating = m({ lights: 60 });
    expect(lineWidth(busy, fitLine(busy, 40, row, floating, 1100 - beside), row, floating)).toBeLessThanOrEqual(1100 - beside);
  });

  it('fits a bit of everything where the notch is no wider than its buttons need, zoomed out', () => {
    const kinds = of(['firstReviews', 1], ['needs', 3], ['reviews', 4], ['merges', 2], ['unread', 9]);
    expect(lineWidth(kinds, fitLine(kinds, 12, open, across, 321), open, across)).toBeLessThanOrEqual(321);
  });
});

describe('the lights of what works', () => {
  it('stand alone while each can be pointed at, then close together, no more than fit', () => {
    expect(lightsOf(LIGHTS_ALONE)).toEqual({ alone: true, drawn: LIGHTS_ALONE });
    expect(lightsOf(LIGHTS_ALONE + 1)).toEqual({ alone: false, drawn: LIGHTS_ALONE + 1 });
    expect(lightsOf(60)).toEqual({ alone: false, drawn: 18 });
  });

  it('are dimmer the further back, three abreast alike, and never out', () => {
    const alone = [0, 1, 2, 3].map((i) => lightAt(i, 4, true));
    expect(alone).toEqual([...alone].sort((a, b) => b - a));
    expect(alone[0]).toBe(1);
    expect([0, 1, 2].map((i) => lightAt(i, 18, false))).toEqual([1, 1, 1]);
    expect(lightAt(17, 18, false)).toBeGreaterThanOrEqual(0.4);
  });
});
