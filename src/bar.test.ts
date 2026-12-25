import { describe, expect, it } from 'vitest';
import { barWidth, currentRow, elsewhereWaits, fitGroups, FLOATING_MAX_WIDTH, FLOATING_SCREEN_ROOM, floatingRoom, NOTCH, notchClip, notchCount, notchDragged, notchOrder, notchPillsRoom, notchRows, notchSizes, plain, projectWaits, ROW_READS, waitingRow, waitingRows, type Metrics, type NotchRow } from './bar';
import { inQueueOrder, leftAfter, placeOf, queueKinds, stepTo, WAITS } from './queue';
import { ALL_PROJECTS, QUEUE_READS, queueRows } from './quick';
import * as fx from './testing/fixtures';
import { SESSION_READS } from './useWaitingQueue';
import type { BarItem, BarReview, BarTodo } from './types';

// Which sessions, PRs and todos the bar shows, and their order, are the engine's (barfeed.rs, with
// tests).

const NOW = 1_790_200_000_000;

describe('fitGroups', () => {
  const metrics = (needs: number[], unread: number[], working: number[], reviews = 0, extra: Partial<Metrics> = {}): Metrics => ({
    pills: { needs, unread, working },
    fold: { needs: 30, unread: 30, working: 30 },
    mark: 24,
    project: 0,
    hearing: [],
    snoozed: 0,
    recent: 0,
    reviews,
    merges: 0,
    due: 0,
    todos: 0,
    note: 0,
    gap: 4,
    divider: 1,
    padding: 5,
    ...extra,
  });

  it('measures the bar as its styles lay it out', () => {
    // padding 10 + mark 24 + divider 1 + pills 100 + 50, with 3 gaps between 4 children.
    expect(barWidth(fitGroups(metrics([100, 50], [], []), 10_000), metrics([100, 50], [], []))).toBe(10 + 24 + 1 + 150 + 3 * 4);
    expect(barWidth([], metrics([], [], []))).toBe(10 + 24);
    // A session that's hearing has a pill in a section of its own, after the mark.
    expect(barWidth([], metrics([], [], [], 0, { hearing: [80] }))).toBe(10 + 24 + 1 + 80 + 2 * 4);
  });

  it('folds nothing when there is room', () => {
    expect(fitGroups(metrics([100], [100], [100]), 10_000)).toEqual([
      { group: 'needs', shown: 1, folded: 0 },
      { group: 'unread', shown: 1, folded: 0 },
      { group: 'working', shown: 1, folded: 0 },
    ]);
  });

  it('folds Working from its last pill back, before touching Your turn', () => {
    const m = metrics([100], [100, 100], [100, 100, 100]);
    const full = barWidth(fitGroups(m, 10_000), m);
    const fits = fitGroups(m, full - 60);
    expect(fits.find((f) => f.group === 'working')).toEqual({ group: 'working', shown: 2, folded: 1 });
    expect(fits.find((f) => f.group === 'unread')).toEqual({ group: 'unread', shown: 2, folded: 0 });
    expect(barWidth(fits, m)).toBeLessThanOrEqual(full - 60);
  });

  it('then folds Your turn, then Needs you, down to one pill each', () => {
    const m = metrics([100, 100], [100, 100], [100, 100], 60);
    const fits = fitGroups(m, 400);
    expect(fits.map((f) => [f.shown, f.folded])).toEqual([
      [2, 0],
      [0, 2],
      [0, 2],
    ]);
    const tight = fitGroups(m, 0);
    expect(tight.map((f) => [f.shown, f.folded])).toEqual([
      [0, 2],
      [0, 2],
      [0, 2],
    ]);
  });

  it('puts the project button beside the mark, and the merges and todos pills beside the reviews', () => {
    const m = metrics([100], [], [], 60, { project: 70, todos: 50 });
    // Mark and project button, a divider, the pill, a divider, reviews and todos: 5 pieces and 2
    // dividers make 7 children with 6 gaps.
    expect(barWidth(fitGroups(m, 10_000), m)).toBe(10 + 24 + 70 + 1 + 100 + 1 + 60 + 50 + 6 * 4);
    const withMerges = metrics([100], [], [], 60, { merges: 55, project: 70, todos: 50 });
    expect(barWidth(fitGroups(withMerges, 10_000), withMerges)).toBe(10 + 24 + 70 + 1 + 100 + 1 + 60 + 55 + 50 + 7 * 4);
    const todosOnly = metrics([], [], [], 0, { todos: 50 });
    expect(barWidth(fitGroups(todosOnly, 10_000), todosOnly)).toBe(10 + 24 + 1 + 50 + 2 * 4);
  });

  it('keeps empty groups off the bar', () => {
    expect(barWidth(fitGroups(metrics([], [80], []), 10_000), metrics([], [80], []))).toBe(10 + 24 + 1 + 80 + 2 * 4);
  });

  it('counts a note at the end, folding pills to make room for it rather than outgrowing the room', () => {
    expect(barWidth([], metrics([], [], [], 0, { note: 120 }))).toBe(10 + 24 + 1 + 120 + 2 * 4);
    const m = metrics([100], [100, 100], [100]);
    const room = barWidth(fitGroups(m, 10_000), m);
    const noted = { ...m, note: 150 };
    const fits = fitGroups(noted, room);
    expect(fits.map((f) => [f.shown, f.folded])).toEqual([
      [1, 0],
      [0, 2],
      [0, 1],
    ]);
    expect(barWidth(fits, noted)).toBeLessThanOrEqual(room);
  });

  it('docked in the notch, counts only the pills, the mark and the project button being beside the camera', () => {
    // Two pills and a gap; Needs you and Your turn with a divider between.
    const docked = metrics([100, 50], [], [], 0, { mark: 0, padding: 0 });
    expect(barWidth(fitGroups(docked, 10_000), docked)).toBe(150 + 4);
    const two = metrics([100], [80], [], 0, { mark: 0, padding: 0 });
    expect(barWidth(fitGroups(two, 10_000), two)).toBe(100 + 1 + 80 + 2 * 4);
    expect(barWidth([], metrics([], [], [], 0, { mark: 0, padding: 0 }))).toBe(0);
  });

  it('leaves room in the floating bar for at least one Needs you pill beside every summary pill', () => {
    // Generous widths for a busy board: the project button beside the mark, all six trailing
    // summary pills (snoozed, recent, reviews, merges, due, ready todos), three fold pills (+88),
    // and a max-width Needs you pill (180px).
    const full = metrics([180, 160], [160, 160], [160, 160], 95, {
      fold: { needs: 55, unread: 55, working: 55 },
      project: 95,
      snoozed: 90,
      recent: 85,
      merges: 95,
      due: 65,
      todos: 75,
    });
    const fits = fitGroups(full, floatingRoom(1440));
    expect(fits.find((f) => f.group === 'needs')?.shown).toBeGreaterThanOrEqual(1);
    expect(barWidth(fits, full)).toBeLessThanOrEqual(FLOATING_MAX_WIDTH);
    expect(floatingRoom(1200)).toBe(FLOATING_MAX_WIDTH);
    expect(floatingRoom(800)).toBe(800 - FLOATING_SCREEN_ROOM);
  });
});

describe('plain', () => {
  it('drops code marks and fills in times', () => {
    expect(plain('Stuck on `gcloud auth login` for {for:' + (NOW - 3 * 3_600_000) + '}', NOW)).toBe('Stuck on gcloud auth login for 3h');
  });
});

describe('project counts', () => {
  const item = (key: string, group: BarItem['group'], project: string): BarItem => fx.barItem({ key, group, project });
  const items = [
    item('n1', 'needs', 'Acme'),
    item('u1', 'unread', 'Acme'),
    item('w1', 'working', 'Acme'),
    item('n2', 'needs', 'Globex'),
    item('n3', 'needs', 'Globex'),
    item('e1', 'needs', 'Elsewhere'),
    item('e2', 'unread', 'Elsewhere'),
  ];
  const projects = ['Acme', 'Globex', 'Elsewhere'];

  it('counts what needs you and finished turns per project, as the quick panel does', () => {
    expect(projectWaits(items, projects)).toEqual({
      Acme: { needs: 1, unread: 1 },
      Globex: { needs: 2, unread: 0 },
      // Elsewhere's count in All projects as every project's do.
      Elsewhere: { needs: 1, unread: 1 },
      [ALL_PROJECTS]: { needs: 4, unread: 2 },
    });
  });

  it('badges the button with what waits in the projects it hides', () => {
    const waits = projectWaits(items, projects);
    expect(elsewhereWaits(waits, projects, 'Acme')).toEqual({ needs: 3, unread: 1 });
    expect(elsewhereWaits(waits, projects, 'Globex')).toEqual({ needs: 2, unread: 2 });
    expect(elsewhereWaits(waits, projects, ALL_PROJECTS)).toEqual({ needs: 0, unread: 0 });
  });
});

describe('the bar docked in the notch', () => {
  // A 14-inch MacBook Pro's notch and screen, and pills 24 tall.
  const notch = { width: 185, height: 32 };
  const screen = { w: 1512, h: 982 };
  const sizes = (side = 60, on = screen, want: { w: number; h: number } | null = null) => notchSizes(notch, 24, side, on, want);

  it('is the notch with a side on each hand while closed', () => {
    expect(sizes().closed).toEqual({ w: 185 + 2 * NOTCH.wing, h: 32 });
  });

  it('is wider on both hands while closed by what a meeting’s countdown takes, in whole points', () => {
    const counting = notchSizes(notch, 24, 60, screen, null, 1, 0, 36.4);
    expect(counting.closed).toEqual({ w: 185 + 2 * (NOTCH.wing + 37), h: 32 });
    // The pills are never narrower than that.
    expect(counting.pills.w).toBeGreaterThanOrEqual(counting.closed.w);
  });

  it('opens one width whatever it shows, the session’s, which the pills fold to fit', () => {
    // The session's usual 680, as much wider than closed on each side in whole points: 681, the
    // closed 273 and 204 a side.
    const s = sizes();
    expect(s.pills).toEqual({ w: 681, h: 32 + 24 + NOTCH.pad });
    expect(s.session.w).toBe(681);
    expect(s.end.w).toBe(681);
    expect(notchPillsRoom(s)).toBe(681 - 2 * NOTCH.pad);
    // A session dragged wider: the pills have its width too, whether it shows or not.
    const wide = sizes(60, screen, { w: 800, h: 300 });
    expect(wide.pills.w).toBe(801);
    expect(notchPillsRoom(wide)).toBe(801 - 2 * NOTCH.pad);
    // Sides beside the camera wider than that: room for each on its hand.
    expect(sizes(400).pills.w).toBe(185 + 2 * (400 + NOTCH.pad));
    expect(sizes(400).session.w).toBe(sizes(400).pills.w);
  });

  it('shows a session under the pills, as tall as a session reads', () => {
    const s = sizes();
    expect(s.session.h).toBe(s.pills.h + NOTCH.session.height);
  });

  it('opens a session no taller than the screen has room for, and never too short to read', () => {
    expect(sizes(60, { w: 1512, h: 500 }).session.h).toBe(500 - NOTCH.session.clear);
    expect(sizes(60, { w: 1512, h: 200 }).session.h).toBe(66 + NOTCH.session.least);
  });

  it('takes the size you drag the session to, within what there’s room for', () => {
    expect(sizes(60, screen, { w: 800, h: 700 }).session).toEqual({ w: 801, h: 66 + 700 });
    // No narrower than a session reads, no shorter than one reads.
    expect(sizes(60, screen, { w: 100, h: 50 }).session).toEqual({ w: 681, h: 66 + NOTCH.session.least });
    // No bigger than the biggest it gets, which leaves some of the screen clear.
    const far = sizes(60, screen, { w: 5000, h: 5000 });
    expect(far.session).toEqual(far.full);
    expect(far.full).toEqual({ w: 1041, h: 982 - NOTCH.session.clear });
    // A small screen has less room.
    expect(sizes(60, { w: 1000, h: 700 }, { w: 5000, h: 5000 }).session).toEqual({ w: 905, h: 700 - NOTCH.session.clear });
  });

  it('opens a zoomed session as much bigger, within the screen, and leaves a dragged one as it was', () => {
    const zoomed = notchSizes(notch, 24, 60, screen, null, 1.25);
    // 850 across, widened to whole points a side; 650 under the pills.
    expect(zoomed.session).toEqual({ w: 851, h: 66 + 650 });
    // The pills open as wide.
    expect(zoomed.pills.w).toBe(851);
    // The window stays as it was, so the zoom resizes only the shape inside it.
    expect(zoomed.full).toEqual(sizes().full);
    expect(zoomed.window).toEqual(sizes().window);
    // Past the most it gets, it grows to the zoomed usual size, within what the screen leaves clear.
    const big = notchSizes(notch, 24, 60, screen, null, 2);
    expect(big.session.w).toBe(1361);
    expect(big.full.w).toBe(1361);
    expect(notchSizes(notch, 24, 60, { w: 1200, h: 982 }, null, 2).session.w).toBe(1105);
    expect(notchSizes(notch, 24, 60, { w: 1512, h: 700 }, null, 2).session.h).toBe(700 - NOTCH.session.clear);
    // A size you dragged it to stays, if it's no narrower than the zoomed usual width.
    expect(notchSizes(notch, 24, 60, screen, { w: 900, h: 500 }, 1.25).session).toEqual({ w: 901, h: 66 + 500 });
  });

  it('pulls a corner out as far on the other side, the notch staying centered', () => {
    const from = { w: 641, h: 520 };
    expect(notchDragged(from, 'right', 30, 40)).toEqual({ w: 701, h: 560 });
    expect(notchDragged(from, 'left', -30, 40)).toEqual({ w: 701, h: 560 });
    expect(notchDragged(from, 'left', 30, -40)).toEqual({ w: 581, h: 480 });
    // The bottom edge only makes it taller.
    expect(notchDragged(from, 'bottom', 30, 40)).toEqual({ w: 641, h: 560 });
  });

  it('keeps one window whatever shows, as big as a session can be dragged', () => {
    const a = sizes();
    const b = sizes(60, screen, { w: 900, h: 300 });
    expect(a.window).toEqual(b.window);
    // Room for the corners and the shadow, whichever reaches further.
    expect(a.window).toEqual({ w: a.full.w + 2 * Math.max(NOTCH.ear.open, NOTCH.shadow.side), h: a.full.h + NOTCH.shadow.bottom });
  });

  it('shows each state through the clip: the notch, a little wider under the pointer, the pills, the session', () => {
    const s = sizes();
    const closed = notchClip(s, 'closed');
    expect(s.full.w - 2 * closed.side).toBe(s.closed.w);
    expect(Number.isInteger(closed.side)).toBe(true);
    expect(s.full.h - closed.bottom).toBe(s.closed.h);
    expect(closed.radius).toBe(NOTCH.radius.closed);
    expect(s.full.w - 2 * notchClip(s, 'hover').side).toBe(s.closed.w + 2 * NOTCH.hover);
    const pills = notchClip(s, 'pills');
    expect(s.full.w - 2 * pills.side).toBe(s.pills.w);
    expect(Number.isInteger(pills.side)).toBe(true);
    expect(s.full.h - pills.bottom).toBe(s.pills.h);
    expect(pills.radius).toBe(NOTCH.radius.open);
    const session = notchClip(s, 'session');
    expect(s.full.w - 2 * session.side).toBe(s.session.w);
    expect(Number.isInteger(session.side)).toBe(true);
    expect(s.full.h - session.bottom).toBe(s.session.h);
    expect(session.radius).toBe(NOTCH.radius.session);
  });

  it('shows the end of what waits under the pills as tall as it needs', () => {
    const s = notchSizes(notch, 24, 60, screen, null, 1, 150.4);
    expect(s.end).toEqual({ w: 681, h: s.pills.h + 151 });
    // As tall as it needs with the session dragged shorter than it, its tip and Next tip included;
    // never past the most the layout has.
    const short = notchSizes(notch, 24, 60, screen, { w: 300, h: 100 }, 1, 300);
    expect(short.session.h).toBe(66 + NOTCH.session.least);
    expect(short.end.h).toBe(66 + 300);
    const tallest = notchSizes(notch, 24, 60, screen, { w: 300, h: 100 }, 1, 5000);
    expect(tallest.end.h).toBe(tallest.full.h);
    const end = notchClip(s, 'end');
    expect(s.full.w - 2 * end.side).toBe(s.end.w);
    expect(Number.isInteger(end.side)).toBe(true);
    expect(s.full.h - end.bottom).toBe(s.end.h);
    expect(end.radius).toBe(NOTCH.radius.session);
  });

  it('counts everything that waits beside the camera, as the most urgent kind among it', () => {
    expect(notchCount({ needs: 2, reviews: 3, merges: 1, due: 0, unread: 1, working: 5 })).toEqual({ kind: 'needs', n: 7 });
    expect(notchCount({ needs: 5, reviews: 0, merges: 0, due: 0, unread: 16, working: 4 })).toEqual({ kind: 'needs', n: 21 });
    expect(notchCount({ needs: 0, reviews: 3, merges: 2, due: 0, unread: 1, working: 5 })).toEqual({ kind: 'reviews', n: 6 });
    expect(notchCount({ needs: 0, reviews: 0, merges: 2, due: 0, unread: 1, working: 5 })).toEqual({ kind: 'merges', n: 3 });
    expect(notchCount({ needs: 0, reviews: 0, merges: 0, due: 0, unread: 1, working: 5 })).toEqual({ kind: 'unread', n: 1 });
    expect(notchCount({ needs: 0, reviews: 0, merges: 0, due: 0, unread: 0, working: 5 })).toEqual({ kind: 'working', n: 5 });
    expect(notchCount({ needs: 0, reviews: 0, merges: 0, due: 0, unread: 0, working: 0 })).toBeNull();
    // Todos due count with the rest, after reviews and merges and ahead of the turns that ended.
    expect(notchCount({ needs: 0, reviews: 0, merges: 0, due: 2, unread: 1, working: 5 })).toEqual({ kind: 'due', n: 3 });
    expect(notchCount({ needs: 1, reviews: 0, merges: 0, due: 2, unread: 0, working: 0 })).toEqual({ kind: 'needs', n: 3 });
    // In your order (`[queue] order`): the first kind there is that has any is drawn, and kinds left out aren't counted.
    const dueFirst = queueKinds(['due', 'needs', 'unread', 'ready']);
    expect(notchOrder(dueFirst)).toEqual(['due', 'needs', 'unread', 'working']);
    expect(notchCount({ needs: 1, reviews: 0, merges: 0, due: 2, unread: 4, working: 0 }, dueFirst)).toEqual({ kind: 'due', n: 7 });
    expect(notchCount({ needs: 1, reviews: 0, merges: 0, due: 0, unread: 4, working: 3 }, queueKinds(['unread', 'needs']))).toEqual({ kind: 'unread', n: 5 });
    expect(notchCount({ needs: 0, reviews: 3, merges: 2, due: 0, unread: 0, working: 0 }, queueKinds(['needs', 'merges', 'reviews', 'unread']))).toEqual({ kind: 'merges', n: 5 });
    expect(notchCount({ needs: 0, reviews: 0, merges: 2, due: 0, unread: 1, working: 0 }, queueKinds(['needs', 'reviews', 'unread']))).toEqual({ kind: 'unread', n: 1 });
  });
});

describe('what the notch works through', () => {
  const item = (key: string, group: BarItem['group'], since: number): BarItem => ({ key, group, status: group === 'needs' ? 'needs' : group, title: key, account: 'claude', laneId: 'l', callsign: 'main', project: 'P', hidden: false, detail: null, since, openTarget: `s|${key}|focus`, target: null, snoozedUntil: null });
  const review = (number: number, since: number): BarReview => ({ key: `o/r#${number}`, number, title: `PR ${number}`, repo: 'r', repoSlug: 'o/r', url: `https://github.com/o/r/pull/${number}`, project: 'P', requestedBy: 'ana', since, updatedAt: since });
  const items = [item('n1', 'needs', 10), item('n2', 'needs', 20), item('u1', 'unread', 30), item('w1', 'working', 5)];
  const reviews = [review(7, 15), review(8, 25)];
  const rows = notchRows(items, reviews);
  const keys = (list: NotchRow[]) => list.map((r) => r.key);

  it('puts the todos due after the reviews, the most overdue first, and the ready ones last of what waits, in your order', () => {
    const todo = (id: string, since: number, order: number): BarTodo => ({ id, title: id, project: 'P', callsign: null, due: null, since, order });
    // Ready todos go by your order, whenever each was made; due ones by their day.
    const withTodos = notchRows(items, reviews, { due: [todo('today', 50, 0), todo('overdue', 1, 3)], ready: [todo('second', 2, 5), todo('first', 90, 1)] });
    expect(keys(withTodos)).toEqual(['n1', 'n2', 'o/r#7', 'o/r#8', 'todo:overdue', 'todo:today', 'u1', 'todo:first', 'todo:second', 'w1']);
    const shown = withTodos.find((r) => r.kind === 'todo');
    expect(shown && ROW_READS.titleOf(shown)).toBe('overdue');
    // Due the same day, they go in your order, as the pill lists them.
    expect(keys(notchRows([], [], { due: [todo('a', 50, 7), todo('b', 50, 2)], ready: [] }))).toEqual(['todo:b', 'todo:a']);
  });

  it('goes on to the ready todos only after what waits that was skipped past', () => {
    const todo = (id: string, since: number, order: number): BarTodo => ({ id, title: id, project: 'P', callsign: null, due: null, since, order });
    const list = notchRows([item('n1', 'needs', 10)], [], { due: [todo('due', 20, 0)], ready: [todo('ready', 1, 1)] });
    // From the due todo, past the session that needs you: that one comes round before the ready todo.
    expect(leftAfter(waitingRows(list), 'todo:due', new Map(), ROW_READS).map((r) => r.key)).toEqual(['n1', 'todo:ready']);
    // And going back from it lands on that session, not the ready todo.
    const view = { waiting: waitingRows(list), reads: ROW_READS, was: null, came: 0 };
    expect(stepTo('back', view, 'todo:due', new Map())?.key).toBe('n1');
  });

  it('lists the sessions that need you, then the reviews asked of you, then the rest, in the bar’s order', () => {
    expect(keys(rows)).toEqual(['n1', 'n2', 'o/r#7', 'o/r#8', 'u1', 'w1']);
    expect(rows.map((r) => r.kind)).toEqual(['session', 'session', 'review', 'review', 'session', 'session']);
    expect(keys(notchRows(items, []))).toEqual(['n1', 'n2', 'u1', 'w1']);
  });

  it('lists the reviews of a repo that puts them first ahead of everything, as the queue goes to them', () => {
    const first = { ...review(9, 40), first: true };
    const withFirst = notchRows(items, [...reviews, first]);
    expect(keys(withFirst)).toEqual(['o/r#9', 'n1', 'n2', 'o/r#7', 'o/r#8', 'u1', 'w1']);
    expect(waitingRow(withFirst, null)?.key).toBe('o/r#9');
    // Behind a session moved to the top, which leads the sessions that need you, so ⌥↓ from it
    // goes to the review as ⌘] does.
    const up = { ...item('n3', 'needs', 30), raised: { at: 50 } };
    const raised = notchRows([up, ...items], [...reviews, first]);
    expect(keys(raised)).toEqual(['n3', 'o/r#9', 'n1', 'n2', 'o/r#7', 'o/r#8', 'u1', 'w1']);
    expect(keys(inQueueOrder(waitingRows(raised), ROW_READS))).toEqual(keys(waitingRows(raised)));
    // A turn that ended, moved to the top, goes first too, as the queue has it; one moved up while
    // it runs stays with the running ones, after everything that waits.
    const turn = { ...item('u2', 'unread', 35), raised: { at: 60 } };
    const running = { ...item('w2', 'working', 1), raised: { at: 70 } };
    expect(keys(notchRows([item('n1', 'needs', 10), turn], [first]))).toEqual(['u2', 'o/r#9', 'n1']);
    expect(keys(notchRows([running], [first]))).toEqual(['o/r#9', 'w2']);
  });

  it('reads a row by its session or its PR', () => {
    expect(rows.map(ROW_READS.sinceOf)).toEqual([10, 20, 15, 25, 30, 5]);
    expect(ROW_READS.titleOf(rows[2])).toBe('#7 PR 7');
    expect(ROW_READS.titleOf(rows[0])).toBe('n1');
  });

  // How it goes from one to the next, and along the bar, is queue.ts's (queue.test.ts).
  it('works through what waits on you, reviews included, and not what’s running', () => {
    expect(keys(waitingRows(rows))).toEqual(['n1', 'n2', 'o/r#7', 'o/r#8', 'u1']);
  });

  it('works through it in the order the bar lists it, which is the queue’s', () => {
    const waiting = waitingRows(notchRows([item('n1', 'needs', 10), item('u1', 'unread', 30), item('u2', 'unread', 40)], reviews));
    expect(keys(inQueueOrder(waiting, ROW_READS))).toEqual(keys(waiting));
  });

  it('goes through what waits in your order, and opens on the first of it', () => {
    const order = queueKinds(['unread', 'merges', 'reviews', 'needs']);
    const prs = [fx.barReview({ key: 'o/r#1', since: 20 }), fx.barReview({ key: 'o/r#2', since: 5, merge: true })];
    const all = notchRows([item('n1', 'needs', 10), item('u1', 'unread', 30)], prs, { due: [], ready: [] }, order);
    expect(keys(waitingRows(all))).toEqual(['u1', 'o/r#2', 'o/r#1', 'n1']);
    expect(waitingRow(all, null, order)?.key).toBe('u1');
    expect(currentRow(all, null, order)?.key).toBe('u1');
    // The default order needs you first, then reviews, then merges, then finished turns.
    expect(keys(waitingRows(notchRows([item('n1', 'needs', 10), item('u1', 'unread', 30)], prs)))).toEqual(['n1', 'o/r#1', 'o/r#2', 'u1']);
    expect(waitingRow(all, null)?.key).toBe('n1');
  });

  it('opens on the latest to wait with the latest first, the running ones as they were', () => {
    const all = notchRows([item('n1', 'needs', 10), item('n2', 'needs', 20), item('w1', 'working', 1), item('w2', 'working', 2)], [], { due: [], ready: [] }, WAITS, true);
    expect(keys(all)).toEqual(['n2', 'n1', 'w1', 'w2']);
    expect(waitingRow(all, null, WAITS, true)?.key).toBe('n2');
    expect(currentRow(all, null, WAITS, true)?.key).toBe('n2');
    expect(currentRow(all, 'n1', WAITS, true)?.key).toBe('n1');
  });

  it('places what waits in the queue as the waiting window and Sessions do', () => {
    const session = fx.session({ key: 'claude:claude:u', status: 'unread', statusSince: 30 });
    const row = queueRows(fx.board({ lanes: [fx.lane({ sessions: [session] })] }), ALL_PROJECTS)[0];
    const pill = notchRows([fx.barItem({ key: session.key, group: 'unread', status: 'unread', since: 30 })], [])[0];
    expect(placeOf(pill, ROW_READS)).toMatchObject({ key: session.key, waits: 'unread', rank: 4, since: 30, first: false, finished: false });
    expect(placeOf(row, QUEUE_READS)).toEqual(placeOf(pill, ROW_READS));
    expect(placeOf({ session }, SESSION_READS)).toEqual(placeOf(pill, ROW_READS));
    // And a finished turn, which is only yours to read, as one that comes after the rest.
    const done = { ...session, finished: { sure: true, why: ['#12 merged'] } };
    const donePill = notchRows([fx.barItem({ key: done.key, group: 'unread', status: 'unread', since: 30, finished: true })], [])[0];
    expect(placeOf(donePill, ROW_READS)).toMatchObject({ key: done.key, waits: 'unread', rank: 4, since: 30, first: false, finished: true });
    expect(placeOf(queueRows(fx.board({ lanes: [fx.lane({ sessions: [done] })] }), ALL_PROJECTS)[0], QUEUE_READS)).toEqual(placeOf(donePill, ROW_READS));
    expect(placeOf({ session: done }, SESSION_READS)).toEqual(placeOf(donePill, ROW_READS));
    const pr = fx.prItem({ key: 'acme/app#7', reviewRequested: true, state: 'open', requestedAt: 15, project: 'Acme' });
    const reviewRow = queueRows(fx.board({ prs: [pr] }), ALL_PROJECTS)[0];
    expect(placeOf(reviewRow, QUEUE_READS)).toEqual(placeOf(notchRows([], [fx.barReview({ key: pr.key, since: 15 })])[0], ROW_READS));
    // And a review whose repo puts reviews first, as one that goes ahead of what needs you.
    const firstRow = queueRows(fx.board({ prs: [{ ...pr, reviewFirst: true }] }), ALL_PROJECTS)[0];
    const firstPill = notchRows([], [fx.barReview({ key: pr.key, since: 15, first: true })])[0];
    expect(placeOf(firstPill, ROW_READS)).toMatchObject({ waits: 'reviews', first: true });
    expect(placeOf(firstRow, QUEUE_READS)).toEqual(placeOf(firstPill, ROW_READS));
    // And a PR ready to merge, in its own kind and never promoted by `reviewFirst`.
    const mergePr = fx.prItem({ key: 'acme/app#8', mine: true, state: 'approved', merge: 'clean', waitsToMerge: true, reviewFirst: true, updatedAt: 12, project: 'Acme' });
    const mergeRow = queueRows(fx.board({ prs: [mergePr] }), ALL_PROJECTS)[0];
    const mergePill = notchRows([], [fx.barReview({ key: mergePr.key, since: 12, merge: true, first: true })])[0];
    expect(placeOf(mergePill, ROW_READS)).toMatchObject({ waits: 'merges', rank: 2, first: false });
    expect(placeOf(mergeRow, QUEUE_READS)).toEqual(placeOf(mergePill, ROW_READS));
  });

  it('opens on the one shown last while it still waits, else the first that waits', () => {
    expect(currentRow(rows, null)?.key).toBe('n1');
    expect(currentRow(rows, 'u1')?.key).toBe('u1');
    expect(currentRow(rows, 'o/r#8')?.key).toBe('o/r#8');
    // One that runs now doesn't keep it from what waits.
    expect(currentRow(rows, 'w1')?.key).toBe('n1');
    expect(currentRow(rows, 'gone')?.key).toBe('n1');
    // Only reviews wait: the first of them.
    expect(currentRow(notchRows([item('w1', 'working', 5)], reviews), null)?.key).toBe('o/r#7');
    // Only finished turns: the one that has waited longest, whatever order they come in.
    expect(currentRow(notchRows([item('u2', 'unread', 40), item('u1', 'unread', 30)], []), null)?.key).toBe('u1');
    // Nothing waits: the one shown last, else the bar's first.
    const running = notchRows([item('w1', 'working', 5), item('w2', 'working', 6)], []);
    expect(currentRow(running, 'w2')?.key).toBe('w2');
    expect(currentRow(running, null)?.key).toBe('w1');
    expect(currentRow([], 'w1')).toBeNull();
  });

  it('opens on what waits from the shortcut, and on nothing that only runs', () => {
    expect(waitingRow(rows, null)?.key).toBe('n1');
    expect(waitingRow(rows, 'u1')?.key).toBe('u1');
    expect(waitingRow(rows, 'w1')?.key).toBe('n1');
    // Nothing waits: none, whatever runs or was shown last, for the end of what waits.
    const running = notchRows([item('w1', 'working', 5), item('w2', 'working', 6)], []);
    expect(waitingRow(running, 'w2')).toBeNull();
    expect(waitingRow(running, null)).toBeNull();
  });
});
