// @ts-expect-error no @types/node
import { readFileSync } from 'node:fs';
// @ts-expect-error no @types/node
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { atWork, closedWing, currentRow, elsewhereWaits, FLOATING_MAX_WIDTH, FLOATING_SCREEN_ROOM, floatingRoom, NOTCH, notchClip, notchDragged, notchLineRoom, notchReach, notchRows, notchSizes, plain, projectWaits, ROW_READS, waitingRow, waitingRows, type NotchHolds, type NotchRow } from './bar';
import { inQueueOrder, leftAfter, placeOf, queueKinds, stepTo, WAITS } from './queue';
import { ALL_PROJECTS, QUEUE_READS, queueRows } from './quick';
import * as fx from './testing/fixtures';
import { SESSION_READS } from './useWaitingQueue';
import type { BarItem, BarReview, BarTodo } from './types';

// Which sessions, PRs and todos the bar shows, and their order, are the engine's (barfeed.rs, with
// tests).

const NOW = 1_790_200_000_000;

describe('the floating bar’s room', () => {
  it('is no wider than reads at a glance, and leaves some of a small screen clear', () => {
    expect(floatingRoom(1440)).toBe(FLOATING_MAX_WIDTH);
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
  // A 14-inch MacBook Pro's notch and screen, a line 60 tall and three names under it.
  const notch = { width: 185, height: 32 };
  const screen = { w: 1512, h: 982 };
  const holds: NotchHolds = { lineH: 60, namesH: 92, side: 60 };
  const sizes = (side = 60, on = screen, want: { w: number; h: number } | null = null) => notchSizes(notch, { ...holds, side }, on, want);
  // Where the line ends: the names, or a session, start there.
  const UNDER = 32 + 60 + NOTCH.pad;

  it('is the notch with a side on each hand while closed', () => {
    expect(sizes().closed).toEqual({ w: 185 + 2 * NOTCH.wing, h: 32 });
  });

  it('is wider on both hands while closed for the line, in one of two sizes, and stays as wide open', () => {
    // The first alone, or the mark, has room beside the camera as it is.
    expect([closedWing(0, 0), closedWing(1, 0)]).toEqual([NOTCH.wing, NOTCH.wing]);
    // Any more of the line, or lights behind it, and it has all the room it ever takes closed.
    expect([closedWing(2, 0), closedWing(0, 1), closedWing(1, 3), closedWing(40, 12)]).toEqual([NOTCH.line, NOTCH.line, NOTCH.line, NOTCH.line]);
    const lined = notchSizes(notch, { ...holds, wing: NOTCH.line }, screen);
    expect(lined.closed).toEqual({ w: 185 + 2 * NOTCH.line, h: 32 });
    // Open, it and its window are as they were: what comes and goes moves only the closed shape.
    expect({ ...lined, closed: null }).toEqual({ ...sizes(), closed: null });
  });

  it('is wider on both hands while closed by what a meeting’s countdown takes, in whole points', () => {
    const counting = notchSizes(notch, { ...holds, soon: 36.4 }, screen);
    expect(counting.closed).toEqual({ w: 185 + 2 * (NOTCH.wing + 37), h: 32 });
    // The line is never narrower than that.
    expect(counting.line.w).toBeGreaterThanOrEqual(counting.closed.w);
  });

  it('opens one width whatever it shows, the session’s, which the line folds to fit', () => {
    // The session's usual 680, as much wider than closed on each side in whole points: 681, the
    // closed 273 and 204 a side.
    const s = sizes();
    expect(s.line).toEqual({ w: 681, h: UNDER + 92 });
    expect(s.session.w).toBe(681);
    expect(s.end.w).toBe(681);
    expect(notchLineRoom(s)).toBe(681 - 2 * NOTCH.pad);
    // A session dragged wider: the line has its width too, whether it shows or not.
    const wide = sizes(60, screen, { w: 800, h: 300 });
    expect(wide.line.w).toBe(801);
    expect(notchLineRoom(wide)).toBe(801 - 2 * NOTCH.pad);
    // Sides beside the camera wider than that: room for each on its hand.
    expect(sizes(400).line.w).toBe(185 + 2 * (400 + NOTCH.pad));
    expect(sizes(400).session.w).toBe(sizes(400).line.w);
  });

  it('shows a session under the line in the names’ place, as tall as a session reads', () => {
    const s = sizes();
    expect(s.under).toBe(UNDER);
    expect(s.session.h).toBe(UNDER + NOTCH.session.height);
    // However many names there were, so the window keeps its size as they come and go.
    expect({ ...notchSizes(notch, { ...holds, namesH: 0 }, screen), line: null }).toEqual({ ...s, line: null });
  });

  it('opens a session no taller than the screen has room for, and never too short to read', () => {
    expect(sizes(60, { w: 1512, h: 500 }).session.h).toBe(500 - NOTCH.session.clear);
    expect(sizes(60, { w: 1512, h: 200 }).session.h).toBe(UNDER + NOTCH.session.least);
  });

  it('says how far past the shape it draws, which is all the window keeps round it at rest', () => {
    // Closed, nothing under it: the window stays within the menu bar, off an Apple Pay sheet.
    for (const state of ['closed', 'hover'] as const) expect(notchReach(state)).toEqual({ side: NOTCH.ear.closed, under: 0 });
    for (const state of ['line', 'session', 'end'] as const) {
      const reach = notchReach(state);
      expect(reach.under).toBe(NOTCH.shadow.bottom);
      expect(reach.side).toBeGreaterThanOrEqual(Math.max(NOTCH.ear.open, NOTCH.shadow.side));
      // The page has that room round the biggest shape.
      const s = sizes(60, screen, { w: 5000, h: 5000 });
      expect(s.full.w + 2 * reach.side).toBeLessThanOrEqual(s.window.w);
      expect(s.full.h + reach.under).toBeLessThanOrEqual(s.window.h);
    }
  });

  it('changes shape in less time than its window waits to be cropped to it', () => {
    const read = (path: string) => readFileSync(fileURLToPath(new URL(path, import.meta.url)), 'utf8');
    const takes = [...read('./ui/Notch.css').matchAll(/--takes: ([\d.]+)s;/g)].map((m) => Number(m[1]) * 1000);
    expect(takes.length).toBeGreaterThanOrEqual(3);
    const waits = Number(/const SETTLED_AFTER: Duration = Duration::from_millis\((\d+)\);/.exec(read('../src-tauri/src/bar.rs'))![1]);
    expect(Math.max(...takes)).toBeLessThan(waits);
  });

  it('takes the size you drag the session to, within what there’s room for', () => {
    expect(sizes(60, screen, { w: 800, h: 700 }).session).toEqual({ w: 801, h: UNDER + 700 });
    // No narrower than a session reads, no shorter than one reads.
    expect(sizes(60, screen, { w: 100, h: 50 }).session).toEqual({ w: 681, h: UNDER + NOTCH.session.least });
    // No bigger than the biggest it gets, which leaves some of the screen clear.
    const far = sizes(60, screen, { w: 5000, h: 5000 });
    expect(far.session).toEqual(far.full);
    expect(far.full).toEqual({ w: 1041, h: 982 - NOTCH.session.clear });
    // A small screen has less room.
    expect(sizes(60, { w: 1000, h: 700 }, { w: 5000, h: 5000 }).session).toEqual({ w: 905, h: 700 - NOTCH.session.clear });
  });

  it('opens a zoomed session as much bigger, within the screen, and leaves a dragged one as it was', () => {
    const zoomed = notchSizes(notch, holds, screen, null, 1.25);
    // 850 across, widened to whole points a side; 650 under the line.
    expect(zoomed.session).toEqual({ w: 851, h: UNDER + 650 });
    // The line opens as wide.
    expect(zoomed.line.w).toBe(851);
    // The window stays as it was, so the zoom resizes only the shape inside it.
    expect(zoomed.full).toEqual(sizes().full);
    expect(zoomed.window).toEqual(sizes().window);
    // Past the most it gets, it grows to the zoomed usual size, within what the screen leaves clear.
    const big = notchSizes(notch, holds, screen, null, 2);
    expect(big.session.w).toBe(1361);
    expect(big.full.w).toBe(1361);
    expect(notchSizes(notch, holds, { w: 1200, h: 982 }, null, 2).session.w).toBe(1105);
    expect(notchSizes(notch, holds, { w: 1512, h: 700 }, null, 2).session.h).toBe(700 - NOTCH.session.clear);
    // A size you dragged it to stays, if it's no narrower than the zoomed usual width.
    expect(notchSizes(notch, holds, screen, { w: 900, h: 500 }, 1.25).session).toEqual({ w: 901, h: UNDER + 500 });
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

  it('shows each state through the clip: the notch, a little wider under the pointer, the line, the session', () => {
    const s = sizes();
    const closed = notchClip(s, 'closed');
    expect(s.full.w - 2 * closed.side).toBe(s.closed.w);
    expect(Number.isInteger(closed.side)).toBe(true);
    expect(s.full.h - closed.bottom).toBe(s.closed.h);
    expect(closed.radius).toBe(NOTCH.radius.closed);
    expect(s.full.w - 2 * notchClip(s, 'hover').side).toBe(s.closed.w + 2 * NOTCH.hover);
    const line = notchClip(s, 'line');
    expect(s.full.w - 2 * line.side).toBe(s.line.w);
    expect(Number.isInteger(line.side)).toBe(true);
    expect(s.full.h - line.bottom).toBe(s.line.h);
    expect(line.radius).toBe(NOTCH.radius.open);
    const session = notchClip(s, 'session');
    expect(s.full.w - 2 * session.side).toBe(s.session.w);
    expect(Number.isInteger(session.side)).toBe(true);
    expect(s.full.h - session.bottom).toBe(s.session.h);
    expect(session.radius).toBe(NOTCH.radius.session);
  });

  it('shows the end of what waits under the line as tall as it needs', () => {
    const s = notchSizes(notch, { ...holds, endH: 150.4 }, screen, null);
    expect(s.end).toEqual({ w: 681, h: UNDER + 151 });
    // As tall as it needs with the session dragged shorter than it, its tip and Next tip included;
    // never past the most the layout has.
    const short = notchSizes(notch, { ...holds, endH: 300 }, screen, { w: 300, h: 100 });
    expect(short.session.h).toBe(UNDER + NOTCH.session.least);
    expect(short.end.h).toBe(UNDER + 300);
    const tallest = notchSizes(notch, { ...holds, endH: 5000 }, screen, { w: 300, h: 100 });
    expect(tallest.end.h).toBe(tallest.full.h);
    const end = notchClip(s, 'end');
    expect(s.full.w - 2 * end.side).toBe(s.end.w);
    expect(Number.isInteger(end.side)).toBe(true);
    expect(s.full.h - end.bottom).toBe(s.end.h);
    expect(end.radius).toBe(NOTCH.radius.session);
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

  it('has the ones that only wait on a command they left running after the ones at work, as the line draws them', () => {
    const held = { ...item('held', 'working', 1), waiting: true };
    expect(keys(notchRows([held, ...items], []))).toEqual(['n1', 'n2', 'u1', 'w1', 'held']);
    expect(atWork([held, ...items]).map((i) => i.key)).toEqual(['w1', 'held']);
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
