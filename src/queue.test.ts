import { afterEach, describe, expect, it } from 'vitest';
import { setPlatform } from './platform';
import type { Raised } from './types';
import { advanceClickHint, answered, asQueued, chordPressed, clickAdvances, firstLeft, inOrder, inQueueOrder, keyStep, left, leftAfter, leftGoesOn, placeOf, QUEUE_CHORDS, queueAdvance, queueKey, queueKinds, seenStep, standing, statusWaits, stepAlong, stepTo, WAITS, waits, withKind, type Handled, type QueueView, type Reads, type Shown, type Waits } from './queue';

// A window's rows, as the bar's pills are: a session's key, when its status began, what it waits
// on you as, its title.
interface Row {
  key: string;
  since: number;
  /** Left out for one that runs, which the queue never lists. */
  waits?: Waits;
  /** A finished turn, or a reply that asks you something. */
  seenable?: boolean;
  raised?: Raised;
  /** A finished turn that's only yours to read. */
  finished?: boolean;
  /** A review whose repo puts reviews first. */
  first?: boolean;
}
const READS: Reads<Row> = {
  keyOf: (r) => r.key,
  sinceOf: (r) => r.since,
  waitsOf: (r) => r.waits ?? 'unread',
  raisedOf: (r) => r.raised,
  finishedOf: (r) => !!r.finished,
  firstOf: (r) => !!r.first,
  titleOf: (r) => `Queue ${r.key}`,
};
const NOW = 1_000;
const keys = (rows: Row[]) => rows.map((r) => r.key);

// What the preview checks walk: A and B need you (B on a call to allow, which ⌘E doesn't answer),
// C and D are finished turns, and W runs.
const A: Row = { key: 'A', since: 10, waits: 'needs', seenable: true };
const B: Row = { key: 'B', since: 20, waits: 'needs' };
const C: Row = { key: 'C', since: 30, waits: 'unread', seenable: true };
const D: Row = { key: 'D', since: 40, waits: 'unread', seenable: true };
const W: Row = { key: 'W', since: 5 };
const WAITING = [A, B, C, D];
const shown = (r: Row): Shown => ({ key: r.key, title: READS.titleOf(r), since: r.since, seenable: !!r.seenable });
/** Sessions' panel in the main window: ⌘E is its own, a row that left without waiting stays, and
 *  ⌥↑ ⌥↓ and ⌃- ⌃⇧- are the window's. */
const sessions = (on: Row | null, waiting = WAITING): QueueView<Row> => ({ waiting, reads: READS, shown: on && shown(on), marksSeen: true, leftStays: true });
/** The session in the notch, and the waiting window: a card that marks seen itself, over
 *  a list it steps along, with a history of its own. */
const card = (on: Row | null, waiting = WAITING, along = [...WAITING, W]): QueueView<Row> => ({ waiting, reads: READS, shown: on && shown(on), along, travels: true });
const none: Handled = new Map();

const key = (init: Partial<KeyboardEvent>) => ({ key: '', code: '', metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...init });

describe('the queue’s keys', () => {
  it('knows each action by its chords', () => {
    expect(queueKey(key({ key: ']', code: 'BracketRight', metaKey: true }))).toBe('next');
    expect(queueKey(key({ key: 'ArrowDown', altKey: true, shiftKey: true }))).toBe('next');
    expect(queueKey(key({ key: '[', code: 'BracketLeft', metaKey: true }))).toBe('back');
    expect(queueKey(key({ key: 'ArrowUp', altKey: true, shiftKey: true }))).toBe('back');
    expect(queueKey(key({ key: 'e', metaKey: true }))).toBe('seen');
    expect(queueKey(key({ key: 'E', code: 'KeyE', metaKey: true }))).toBe('seen');
    expect(queueKey(key({ key: 'ArrowDown', altKey: true }))).toBe('down');
    expect(queueKey(key({ key: 'ArrowUp', altKey: true }))).toBe('up');
    expect(queueKey(key({ key: '-', code: 'Minus', ctrlKey: true }))).toBe('historyBack');
    expect(queueKey(key({ key: '_', code: 'Minus', ctrlKey: true, shiftKey: true }))).toBe('historyForward');
  });

  it('takes ] and [ by where the keys are, with ⌥ held or not, and - by what it types or where it is', () => {
    // A layout that types ] or [ with ⌥ has another character on the key.
    expect(queueKey(key({ key: '+', code: 'BracketRight', metaKey: true }))).toBe('next');
    expect(queueKey(key({ key: '‘', code: 'BracketRight', metaKey: true, altKey: true }))).toBe('next');
    expect(queueKey(key({ key: ']', code: 'Digit6', metaKey: true, altKey: true }))).toBeNull();
    expect(queueKey(key({ key: 'ü', code: 'BracketLeft', metaKey: true }))).toBe('back');
    expect(queueKey(key({ key: '“', code: 'BracketLeft', metaKey: true, altKey: true }))).toBe('back');
    expect(queueKey(key({ key: '[', code: 'Digit5', metaKey: true, altKey: true }))).toBeNull();
    // ⌘⇧[ is a different chord.
    expect(queueKey(key({ key: '{', code: 'BracketLeft', metaKey: true, shiftKey: true }))).toBeNull();
    expect(queueKey(key({ key: 'ß', code: 'Minus', ctrlKey: true }))).toBe('historyBack');
    expect(queueKey(key({ key: '-', code: 'Slash', ctrlKey: true }))).toBe('historyBack');
  });

  it('leaves other chords alone: a key with more or fewer modifiers isn’t the queue’s', () => {
    // The arrows alone are the list's or the text's; ⌃⌘↑ ⌃⌘↓ move a pin.
    expect(queueKey(key({ key: 'ArrowDown' }))).toBeNull();
    expect(queueKey(key({ key: 'ArrowDown', shiftKey: true }))).toBeNull();
    expect(queueKey(key({ key: 'ArrowDown', ctrlKey: true, metaKey: true }))).toBeNull();
    expect(queueKey(key({ key: 'ArrowDown', altKey: true, metaKey: true }))).toBeNull();
    // ⇧⌘] is the next tab's in other apps, ⌃⌘E the emoji picker's, ⌥⌘E nothing's here.
    expect(queueKey(key({ key: ']', code: 'BracketRight', metaKey: true, shiftKey: true }))).toBeNull();
    expect(queueKey(key({ key: 'e', metaKey: true, ctrlKey: true }))).toBeNull();
    expect(queueKey(key({ key: 'e', metaKey: true, altKey: true }))).toBeNull();
    expect(queueKey(key({ key: 'e', metaKey: true, shiftKey: true }))).toBeNull();
    expect(queueKey(key({ key: 'e' }))).toBeNull();
    // ⌘- zooms, and ⌃⌥- isn't the history's.
    expect(queueKey(key({ key: '-', code: 'Minus', metaKey: true }))).toBeNull();
    expect(queueKey(key({ key: '-', code: 'Minus', ctrlKey: true, altKey: true }))).toBeNull();
  });

  it('has every chord its table lists, and no chord twice', () => {
    const all = Object.values(QUEUE_CHORDS).flat();
    expect(new Set(all).size).toBe(all.length);
    expect(chordPressed('Cmd+E', key({ key: 'e', metaKey: true }))).toBe(true);
    expect(chordPressed('Cmd+E', key({ key: 'e', metaKey: true, altKey: true }))).toBe(false);
    // ` by what it types, or where it is where it's a dead key.
    expect(chordPressed('Ctrl+`', key({ key: '`', code: 'Backquote', ctrlKey: true }))).toBe(true);
    expect(chordPressed('Ctrl+`', key({ key: 'Dead', code: 'Backquote', ctrlKey: true }))).toBe(true);
    expect(chordPressed('Ctrl+`', key({ key: '`', code: 'Backquote', ctrlKey: true, shiftKey: true }))).toBe(false);
  });
});

describe('the queue’s order', () => {
  it('is the most urgent kind first, each first come, first served, whatever order a window lists them in', () => {
    const review: Row = { key: 'R', since: 5, waits: 'reviews' };
    expect(keys(inQueueOrder([D, review, C, B, A], READS))).toEqual(['A', 'B', 'R', 'C', 'D']);
    // A key settles a tie.
    const twin: Row = { ...C, key: 'C2' };
    expect(keys(inQueueOrder([twin, C], READS))).toEqual(['C', 'C2']);
  });

  it('puts the reviews of a repo that puts them first ahead of the sessions that need you, and the rest after', () => {
    const first: Row = { key: 'F', since: 50, waits: 'reviews', first: true };
    const other: Row = { key: 'R', since: 5, waits: 'reviews' };
    // Only reviews are promoted by `first`: a merge stays in its own kind.
    const merge: Row = { key: 'M', since: 1, waits: 'merges', first: true };
    expect(keys(inQueueOrder([D, other, merge, C, first, B, A], READS))).toEqual(['F', 'A', 'B', 'R', 'M', 'C', 'D']);
    // One moved to the top still goes ahead of it.
    expect(keys(inQueueOrder([first, { ...C, raised: { at: 100 } }, A], READS))).toEqual(['C', 'F', 'A']);
    // Answered, it's on to the sessions that need you, and it comes round after the rest.
    expect(keys(leftAfter([A, first, B, C], 'F', none, READS))).toEqual(['A', 'B', 'C']);
    expect(keys(leftAfter([A, first, B, C], 'A', none, READS))).toEqual(['B', 'C', 'F']);
  });

  it('leaves the finished turns that are only yours to read for after the ones that want something', () => {
    // C has waited longer than D, but nothing is left for you there; it's still ahead of nothing
    // that needs you, and one moved to the top goes first all the same.
    const wrapped: Row = { ...C, finished: true };
    expect(keys(inQueueOrder([wrapped, D, B, A], READS))).toEqual(['A', 'B', 'D', 'C']);
    expect(keys(leftAfter([A, B, wrapped, D], 'B', new Map(), READS))).toEqual(['D', 'C', 'A']);
    expect(keys(inQueueOrder([{ ...wrapped, raised: { at: 100 } }, D, A], READS))).toEqual(['C', 'A', 'D']);
  });

  it('puts one that waits again after you answered it behind the ones that waited longer', () => {
    // C's turn ended again after you answered it: D has waited longer now.
    const again = WAITING.map((r) => (r.key === 'C' ? { ...r, since: 50 } : r));
    expect(keys(inQueueOrder(again, READS))).toEqual(['A', 'B', 'D', 'C']);
    expect(keys(leftAfter(again, 'B', new Map([['C', 30]]), READS))).toEqual(['D', 'C', 'A']);
  });

  it('goes to the ones moved to the top first, whatever they wait as, yours before an agent’s, the latest first', () => {
    const top = (r: Row, at: number, agent = false): Row => ({ ...r, raised: { at, agent } });
    // D, a finished turn you moved up, goes ahead of A and B, which need you.
    expect(keys(inQueueOrder([A, B, C, top(D, 100)], READS))).toEqual(['D', 'A', 'B', 'C']);
    // The latest you moved first, and an agent's after every one of yours.
    expect(keys(inQueueOrder([top(A, 100), top(B, 300, true), C, top(D, 200)], READS))).toEqual(['D', 'A', 'B', 'C']);
    // Dealt with, it's on to the rest as they were, from the top.
    const raised = [A, B, C, top(D, 100)];
    expect(keys(leftAfter(raised, 'D', none, READS))).toEqual(['A', 'B', 'C']);
    // Its wait stays its own, so what you've dealt with stays dealt with.
    expect(placeOf(top(D, 100), READS).since).toBe(D.since);
    expect(keys(leftAfter(raised, 'A', new Map([['D', D.since]]), READS))).toEqual(['B', 'C']);
  });

  it('goes next to one moved to the top while you were on another, but not back to one you went past', () => {
    const top = (r: Row, at: number): Row => ({ ...r, raised: { at } });
    // On B since 100, D was moved up at 150: next is D, then on from B.
    expect(keys(leftAfter([A, B, C, top(D, 150)], 'B', none, READS, null, 100))).toEqual(['D', 'C', 'A']);
    // Moved up before you came to B (you went past it), it comes round as a skipped one does.
    expect(keys(leftAfter([A, B, C, top(D, 50)], 'B', none, READS, null, 100))).toEqual(['C', 'D', 'A']);
    // Skipping from one moved up to the other, and on, never goes back round to the first.
    const both = [top(A, 60), top(B, 50), C, D];
    expect(keys(leftAfter(both, 'A', none, READS, null, 70))).toEqual(['B', 'C', 'D']);
    expect(keys(leftAfter(both, 'B', none, READS, null, 80))).toEqual(['C', 'D', 'A']);
    expect(keys(leftAfter(both, 'C', none, READS, null, 90))).toEqual(['D', 'A', 'B']);
    // One an agent moved up while you were on one you moved there waits behind the rest of yours.
    const yours = [top(A, 60), top(B, 50), { ...C, raised: { at: 150, agent: true } }, D];
    expect(keys(leftAfter(yours, 'A', none, READS, null, 100))).toEqual(['B', 'C', 'D']);
    // Urgent while it worked, its turn ended once you were on B: it's next, though it was marked
    // long before; ended before that, you went past it.
    const urgent = (since: number): Row => ({ ...D, since, raised: { at: 10, kind: 'urgent' } });
    expect(keys(leftAfter([A, B, C, urgent(150)], 'B', none, READS, null, 100))).toEqual(['D', 'C', 'A']);
    expect(keys(leftAfter([A, B, C, urgent(50)], 'B', none, READS, null, 100))).toEqual(['C', 'D', 'A']);
    // And a window that shows the one moved up says it's next.
    expect(stepTo('next', { ...card(B, [A, B, C, top(D, 150)]), came: 100 }, 'B', none)?.key).toBe('D');
  });

  it('goes by kind in your order, a review whose repo puts reviews first still ahead of them all', () => {
    const review: Row = { key: 'R', since: 5, waits: 'reviews' };
    const merge: Row = { key: 'M', since: 2, waits: 'merges' };
    const due: Row = { key: 'T', since: 1, waits: 'due' };
    const yours = inOrder(READS, queueKinds(['unread', 'merges', 'due', 'reviews', 'needs']));
    expect(keys(inQueueOrder([A, B, C, D, review, merge, due], yours))).toEqual(['C', 'D', 'M', 'T', 'R', 'A', 'B']);
    expect(keys(inQueueOrder([A, C, { key: 'F', since: 50, waits: 'reviews', first: true }], yours))).toEqual(['F', 'C', 'A']);
    expect(keys(leftAfter([A, B, C, D], 'D', none, yours))).toEqual(['A', 'B', 'C']);
    // One no longer listed, placed before the order changed, goes on from where its kind stands
    // now: A needed you, and B, which still does, comes before the turns ended that now lead.
    expect(keys(leftAfter([B, C, D], 'A', none, yours, placeOf(A, READS)))).toEqual(['B', 'C', 'D']);
    // The same reads for the same order, so a window's hooks see them change only when it does.
    expect(inOrder(READS, queueKinds(['unread', 'merges', 'due', 'reviews', 'needs']))).toBe(yours);
    expect(inOrder(READS, queueKinds())).not.toBe(yours);
  });

  it('goes to the latest first within a kind with newest_first, the kinds, the ones moved up and the todos as they were', () => {
    const stack = asQueued(READS, { newest_first: true });
    const reviews: Row[] = [{ key: 'R1', since: 5, waits: 'reviews' }, { key: 'R2', since: 6, waits: 'reviews' }];
    const merges: Row[] = [{ key: 'M1', since: 1, waits: 'merges' }, { key: 'M2', since: 2, waits: 'merges' }];
    const todos: Row[] = [{ key: 'T1', since: 1, waits: 'due' }, { key: 'T2', since: 2, waits: 'due' }, { key: 'Y1', since: 1, waits: 'ready' }, { key: 'Y2', since: 2, waits: 'ready' }];
    expect(keys(inQueueOrder([A, B, C, D, ...reviews, ...merges, ...todos], stack))).toEqual(['B', 'A', 'R2', 'R1', 'M2', 'M1', 'T1', 'T2', 'D', 'C', 'Y1', 'Y2']);
    // One moved to the top, a review that goes first and a turn that's only yours to read go where
    // they do the longest first.
    const first: Row = { key: 'F', since: 1, waits: 'reviews', first: true };
    expect(keys(inQueueOrder([A, B, C, { ...D, finished: true }, first], stack))).toEqual(['F', 'B', 'A', 'C', 'D']);
    expect(keys(inQueueOrder([A, B, { ...C, raised: { at: 100 } }], stack))).toEqual(['C', 'B', 'A']);
    // A key settles a tie the same way, and the same setting reads the same.
    expect(keys(inQueueOrder([{ ...C, key: 'C2' }, C], stack))).toEqual(['C', 'C2']);
    expect(asQueued(READS, { newest_first: true })).toBe(stack);
    expect(asQueued(READS, {})).toBe(asQueued(READS));
    expect(asQueued(READS, {})).not.toBe(stack);
  });

  it('goes next to one that came to wait since you came, the latest first, but not back to one you went past', () => {
    const stack = asQueued(READS, { newest_first: true });
    const late: Row = { key: 'N', since: 150, waits: 'unread' };
    // On C since 100, skipped to from D: N comes to wait, so it's next, and D still comes round last.
    expect(keys(leftAfter([A, C, D, late], 'C', none, stack, null, 100))).toEqual(['N', 'A', 'D']);
    // It was there as you came to C, and you went past it.
    expect(keys(leftAfter([A, C, D, late], 'C', none, stack, null, 200))).toEqual(['A', 'N', 'D']);
    // The longest first, it joins the end.
    expect(keys(leftAfter([A, C, D, late], 'C', none, READS, null, 100))).toEqual(['D', 'N', 'A']);
    // A turn of one you answered that ended again since is the latest; one still as you left it isn't.
    expect(keys(leftAfter([A, C, late], 'C', new Map([['N', 40]]), stack, null, 100))).toEqual(['N', 'A']);
    expect(keys(leftAfter([A, C, late], 'C', new Map([['N', 150]]), stack, null, 100))).toEqual(['A']);
    // A todo come due since isn't by its wait, so it comes round as it does the longest first.
    expect(keys(leftAfter([A, C, { key: 'T', since: 150, waits: 'due' }], 'C', none, stack, null, 100))).toEqual(['A', 'T']);
  });

  it('doesn’t come back to one you skipped for what came since, the latest first', () => {
    const stack = asQueued(READS, { newest_first: true });
    const at = (key: string, since: number): Row => ({ key, since, waits: 'unread' });
    const [old, mid, top] = [at('old', 10), at('mid', 20), at('top', 30)];
    // On mid, with top skipped to get there, New comes: it's next, then on past mid to old, and
    // round to the ones skipped, the first skipped first.
    const past = new Map([['top', { since: 30, at: 100 }], ['mid', { since: 20, at: 160 }]]);
    const now = [old, mid, top, at('New', 150)];
    expect(keys(leftAfter(now, 'mid', none, stack, null, 110, new Map([['top', { since: 30, at: 100 }]])))).toEqual(['New', 'old', 'top']);
    expect(keys(leftAfter(now, 'New', none, stack, null, 160, past))).toEqual(['old', 'top', 'mid']);
    // Back is the one you came from.
    const view = { ...card(at('New', 150), now), reads: stack, came: 160, passed: past };
    expect(stepTo('back', view, 'New', none)?.key).toBe('mid');
    // One skipped that waits on you anew, or is moved to the top, isn't one you went past.
    expect(keys(leftAfter([old, at('mid', 170), top, at('New', 150)], 'New', none, stack, null, 160, past))).toEqual(['mid', 'old', 'top']);
    expect(keys(leftAfter([old, { ...mid, raised: { at: 170 } }, top, at('New', 150)], 'New', none, stack, null, 160, past))).toEqual(['mid', 'old', 'top']);
    // The longest first, what comes joins the end, so the order alone says where you've been.
    expect(keys(leftAfter(now, 'New', none, READS, null, 160, past))).toEqual(['old', 'mid', 'top']);
  });

  it('keeps what a step goes past, and lets go of one gone back to', () => {
    const view = { ...card(A), passed: new Map([['C', { since: 30, at: 5 }]]) };
    const on = keyStep(view, none, 'next', NOW);
    expect([on.to?.key, [...(on.passed ?? [])]]).toEqual(['B', [['C', { since: 30, at: 5 }], ['A', { since: 10, at: NOW }]]]);
    expect([...(keyStep({ ...card(D), passed: on.passed }, none, 'back', NOW).passed ?? [])].map(([k]) => k)).toEqual(['A']);
    // Dealt with isn't gone past, and a step along the window's own list starts anew.
    expect(answered(view, none, 'A', 'sent.', NOW).passed).toBe(view.passed);
    expect(keyStep(view, none, 'down', NOW).passed).toBeUndefined();
  });

  it('goes on from where an answered one stood in the direction as it is now', () => {
    // C was answered while the longest wait went first; since, the latest does.
    const stack = asQueued(READS, { newest_first: true });
    const E: Row = { key: 'E', since: 20, waits: 'unread' };
    expect(keys(leftAfter([D, E], 'C', none, stack, placeOf(C, READS)))).toEqual(['E', 'D']);
    expect(keys(leftAfter([D, E], 'C', none, READS, placeOf(C, stack)))).toEqual(['D', 'E']);
  });

  it('reads your order as the engine does: each kind once, ready todos last, and sessions always in it', () => {
    expect(queueKinds()).toEqual(WAITS);
    expect(queueKinds(null)).toBe(queueKinds());
    expect(queueKinds(['due', 'unread', 'needs'])).toEqual(['due', 'unread', 'needs']);
    // The same order read twice is the same list.
    expect(queueKinds(['due', 'unread', 'needs'])).toBe(queueKinds(['due', 'unread', 'needs']));
    // A session's kind left out goes where the default has it among the rest (config.rs
    // `QueueCfg::kinds`, whose test these cases are).
    expect(queueKinds(['reviews', 'ready'])).toEqual(['needs', 'reviews', 'unread', 'ready']);
    expect(queueKinds(['ready', 'due', 'needs', 'unread'])).toEqual(['due', 'needs', 'unread', 'ready']);
    expect(queueKinds(['ready', 'due'])).toEqual(['needs', 'due', 'unread', 'ready']);
    expect(queueKinds(['needs', 'Reviews', 'unread', 'needs'])).toEqual(['needs', 'unread']);
    // An empty order has only the sessions', whatever was read before it, and a name with a comma
    // in it is none, whatever order has the two apart.
    expect(queueKinds([])).toEqual(['needs', 'unread']);
    expect(queueKinds()).toEqual(WAITS);
    expect(queueKinds(['needs,reviews', 'unread'])).toEqual(['needs', 'unread']);
    expect(queueKinds(['needs', 'reviews', 'unread'])).toEqual(['needs', 'reviews', 'unread']);
    // Turned on in Settings, a kind goes where the default has it.
    expect(withKind(['reviews', 'needs', 'unread'], 'due')).toEqual(['reviews', 'needs', 'due', 'unread']);
    expect(withKind(['reviews', 'needs', 'unread'], 'merges')).toEqual(['reviews', 'needs', 'merges', 'unread']);
    expect(withKind(['needs', 'due', 'unread'], 'merges')).toEqual(['needs', 'merges', 'due', 'unread']);
    expect(withKind(['due', 'needs', 'unread'], 'ready')).toEqual(['due', 'needs', 'unread', 'ready']);
    expect(withKind(['unread', 'needs'], 'reviews')).toEqual(['reviews', 'unread', 'needs']);
  });

  it('names what a session waits as by its status', () => {
    expect(statusWaits('needs')).toBe('needs');
    expect(statusWaits('error')).toBe('needs');
    expect(statusWaits('unread')).toBe('unread');
  });
});

describe('what’s left after a session', () => {
  it('goes on from the session answered, then back to the ones skipped', () => {
    expect(keys(leftAfter(WAITING, 'A', none, READS))).toEqual(['B', 'C', 'D']);
    expect(keys(leftAfter(WAITING, 'C', none, READS))).toEqual(['D', 'A', 'B']);
    // Not in the queue, and never was while shown (it runs): from the top.
    expect(keys(leftAfter(WAITING, 'W', none, READS))).toEqual(['A', 'B', 'C', 'D']);
    expect(keys(leftAfter(WAITING, 'gone', none, READS))).toEqual(['A', 'B', 'C', 'D']);
  });

  it('goes on from where an answered one stood once the list no longer has it', () => {
    // B's call was allowed and the board shows it working before the answer's in: on to C, and
    // A, which you skipped to get to B, still comes after the rest.
    const rest = [A, C, D];
    expect(keys(leftAfter(rest, 'B', none, READS, placeOf(B, READS)))).toEqual(['C', 'D', 'A']);
    expect(answered({ ...card(B, rest), was: placeOf(B, READS) }, none, 'B', 'Allowed it.', NOW)).toMatchObject({ went: 'on', to: C });
    expect(standing({ ...card(B, rest), was: placeOf(B, READS) }, none)?.left.map((r) => r.key)).toEqual(['C', 'D', 'A']);
    // Where another session stood says nothing of this one's.
    expect(keys(leftAfter(rest, 'W', none, READS, placeOf(B, READS)))).toEqual(['A', 'C', 'D']);
  });

  it('takes one that comes to wait ahead of where you are round after the rest, as one you skipped', () => {
    // On C, your turn: N comes to need you. It's done after D, before going round to A and B.
    const n: Row = { key: 'N', since: 50, waits: 'needs' };
    expect(keys(leftAfter([...WAITING, n], 'C', none, READS))).toEqual(['D', 'A', 'B', 'N']);
  });

  it('leaves out what you dealt with until it waits on you anew', () => {
    const handled: Handled = new Map([['B', 20]]);
    expect(keys(leftAfter(WAITING, 'A', handled, READS))).toEqual(['C', 'D']);
    const again = WAITING.map((r) => (r.key === 'B' ? { ...r, since: 50 } : r));
    expect(keys(leftAfter(again, 'A', handled, READS))).toEqual(['B', 'C', 'D']);
  });

  it('says whether a session waits itself, dealt with or not', () => {
    expect(waits(WAITING, 'B', READS.keyOf)).toBe(true);
    expect(waits(WAITING, 'W', READS.keyOf)).toBe(false);
  });

  it('gives the strip what’s left and whether the session shown waits', () => {
    expect(standing(sessions(null), none)).toBeNull();
    const on = standing(sessions(A), none);
    expect(on && keys(on.left)).toEqual(['B', 'C', 'D']);
    expect(on?.waiting).toBe(true);
    // On one that doesn't wait, the strip says what does, not what more.
    const running = standing(card(W), new Map([['A', 10]]));
    expect(running && keys(running.left)).toEqual(['B', 'C', 'D']);
    expect(running?.waiting).toBe(false);
  });

  it('gives a window that shows nothing the first not dealt with, and the next that comes to wait', () => {
    expect(firstLeft(card(null), none)).toBe(A);
    // After the last: what the board still shows waiting until it catches up isn't gone back to.
    const all: Handled = new Map(WAITING.map((r) => [r.key, r.since]));
    expect(firstLeft(card(null), all)).toBeUndefined();
    // One that waits on you anew, or for the first time, is.
    const fresh: Row = { key: 'E', since: 60, waits: 'unread' };
    expect(firstLeft(card(null, [...WAITING, fresh]), all)).toBe(fresh);
    expect(firstLeft(card(null, WAITING.map((r) => (r.key === 'C' ? { ...r, since: 70 } : r))), all)?.key).toBe('C');
    expect(firstLeft(card(null, []), none)).toBeUndefined();
  });
});

describe('⌘] ⌥⇧↓ and ⌘[ ⌥⇧↑', () => {
  it('skip to the next that waits, and back to the one before', () => {
    const q = { waiting: WAITING, reads: READS };
    expect(stepTo('next', q, 'A', none)?.key).toBe('B');
    expect(stepTo('back', q, 'B', none)?.key).toBe('A');
    // From the first, back is round to the last; from the last, on is round to the first.
    expect(stepTo('back', q, 'A', none)?.key).toBe('D');
    expect(stepTo('next', q, 'D', none)?.key).toBe('A');
    // From one that runs, the first that waits.
    expect(stepTo('next', q, 'W', none)?.key).toBe('A');
  });

  it('deal with nothing, and take back what the strip said', () => {
    const step = keyStep(sessions(C), none, 'next', NOW);
    expect(step).toMatchObject({ taken: true, went: 'on', to: D, words: null });
    expect(step.handled).toBe(none);
    expect(keyStep(card(B), none, 'back', NOW)).toMatchObject({ taken: true, went: 'on', to: A, words: null });
  });

  it('pass over the ones dealt with: a skipped one comes round again, they don’t', () => {
    // A and B answered, C skipped: from D the next is C again.
    const handled: Handled = new Map([['A', 10], ['B', 20]]);
    expect(keyStep(sessions(D), handled, 'next', NOW).to).toBe(C);
    expect(keyStep(sessions(C), handled, 'back', NOW).to).toBe(D);
  });

  it('go nowhere with nothing else waiting, and are still the queue’s keys', () => {
    expect(keyStep(sessions(A, [A]), none, 'next', NOW)).toMatchObject({ taken: true, went: 'last' });
    expect(keyStep(sessions(A, [A]), none, 'next', NOW).to).toBeUndefined();
    expect(keyStep(card(W, []), none, 'back', NOW)).toMatchObject({ taken: true, went: 'last' });
  });

  it('are nobody’s with no session shown, but the window’s history', () => {
    expect(keyStep(sessions(null), none, 'next', NOW)).toMatchObject({ taken: false });
    expect(keyStep(sessions(null), none, 'historyBack', NOW)).toMatchObject({ taken: false });
    // At the end of what waits, ⌃- goes back to the one just finished.
    expect(keyStep(card(null), none, 'historyBack', NOW)).toMatchObject({ taken: true, travel: 'back' });
    expect(keyStep(card(null), none, 'historyForward', NOW)).toMatchObject({ taken: true, travel: 'forward' });
  });
});

describe('⌘E', () => {
  it('is written once: seen, skip or stay', () => {
    // A finished turn or a reply that asks: marked seen, whether it waits on you or is snoozed.
    expect(seenStep(true, true)).toBe('seen');
    expect(seenStep(true, false)).toBe('seen');
    // Nothing to mark seen: one that runs is skipped as ⌘] skips; a call to allow stays.
    expect(seenStep(false, false)).toBe('skip');
    expect(seenStep(false, true)).toBe('stay');
  });

  it('marks a finished turn seen and goes on, where the window runs it', () => {
    const step = keyStep(sessions(A), none, 'seen', NOW);
    expect(step).toMatchObject({ taken: true, markSeen: 'A', went: 'on', to: B, words: 'Queue A: marked seen.' });
    expect([...step.handled]).toEqual([['A', 10]]);
  });

  it('skips a row that waits with nothing to mark seen or answer, as a review asked of you', () => {
    const step = keyStep({ ...card(B), shown: { ...shown(B), seenable: false, skipsOnSeen: true } }, none, 'seen', NOW);
    expect(step).toMatchObject({ taken: true, went: 'on', to: C, words: null });
    expect(step.markSeen).toBeUndefined();
    expect([...step.handled]).toEqual([]);
  });

  it('marks seen and stays on a row that didn’t wait on you', () => {
    // A finished turn that's snoozed, say: it isn't in the queue.
    const snoozed: Row = { key: 'S', since: 1, waits: 'unread', seenable: true };
    const step = keyStep(sessions(snoozed), none, 'seen', NOW);
    expect(step).toMatchObject({ taken: true, markSeen: 'S', went: 'stay' });
    expect(step.to).toBeUndefined();
  });

  it('leaves one to mark seen to the card that shows it', () => {
    expect(keyStep(card(A), none, 'seen', NOW)).toMatchObject({ taken: false });
    expect(keyStep(card(A), none, 'seen', NOW).markSeen).toBeUndefined();
  });

  it('does nothing on a call to allow', () => {
    expect(keyStep(sessions(B), none, 'seen', NOW)).toMatchObject({ taken: false, went: 'stay' });
    expect(keyStep(card(B), none, 'seen', NOW)).toMatchObject({ taken: false, went: 'stay' });
  });

  it('sets aside one that needs you while its side conversation answers, and goes on, where the window runs it', () => {
    const aside = (view: QueueView<Row>): QueueView<Row> => ({ ...view, shown: { ...shown(B), asides: true } });
    const step = keyStep(aside(sessions(B)), none, 'seen', NOW);
    expect(step).toMatchObject({ taken: true, setAside: 'B', went: 'on', to: C, words: 'Queue B: set aside.' });
    expect(step.markSeen).toBeUndefined();
    // Not kept as dealt with: it waits on you again, as it was, once its side conversation has
    // answered.
    expect(step.handled.has('B')).toBe(false);
    // A card sets it aside from its own strip, as it marks seen.
    expect(keyStep(aside(card(B)), none, 'seen', NOW)).toMatchObject({ taken: false });
  });

  it('goes on from one that runs as ⌘] does, and marks nothing seen, in every window', () => {
    for (const view of [sessions(W), card(W)]) {
      const step = keyStep(view, none, 'seen', NOW);
      expect(step).toMatchObject({ taken: true, went: 'on', to: A, words: null });
      expect(step.markSeen).toBeUndefined();
      expect(step.handled).toBe(none);
    }
    // One that waited when it was shown and runs now is no longer in the list.
    expect(keyStep(card(B, [A, C, D]), none, 'seen', NOW)).toMatchObject({ taken: true, to: A });
  });
});

describe('⌥↑ ⌥↓', () => {
  const along = [A, B, C, W];

  it('step along everything listed, the running ones too, stopping at the ends', () => {
    expect(stepAlong(along, 'B', 1, READS.keyOf)?.key).toBe('C');
    expect(stepAlong(along, 'B', -1, READS.keyOf)?.key).toBe('A');
    expect(stepAlong(along, 'A', -1, READS.keyOf)?.key).toBe('A');
    expect(stepAlong(along, 'W', 1, READS.keyOf)?.key).toBe('W');
    // From one the rows don't list: the first, or the last going back.
    expect(stepAlong(along, 'gone', 1, READS.keyOf)?.key).toBe('A');
    expect(stepAlong(along, 'gone', -1, READS.keyOf)?.key).toBe('W');
    expect(stepAlong([], 'A', 1, READS.keyOf)).toBeNull();
  });

  it('show the one stepped to, and take the key even at an end', () => {
    expect(keyStep(card(C, WAITING, along), none, 'down', NOW)).toMatchObject({ taken: true, went: 'on', to: W, words: null });
    expect(keyStep(card(W, WAITING, along), none, 'down', NOW)).toMatchObject({ taken: true, went: 'last' });
    expect(keyStep(card(A, WAITING, along), none, 'up', NOW).to).toBeUndefined();
  });

  it('are the window’s own where it gives no list to step along', () => {
    expect(keyStep(sessions(B), none, 'down', NOW)).toMatchObject({ taken: false });
  });
});

describe('⌃- ⌃⇧-', () => {
  it('go through the window’s history where it has one for them', () => {
    expect(keyStep(card(A), none, 'historyBack', NOW)).toMatchObject({ taken: true, travel: 'back' });
    expect(keyStep(card(A), none, 'historyForward', NOW)).toMatchObject({ taken: true, travel: 'forward' });
  });

  it('are the window’s own elsewhere', () => {
    expect(keyStep(sessions(A), none, 'historyBack', NOW)).toMatchObject({ taken: false });
    expect(keyStep(sessions(A), none, 'historyBack', NOW).travel).toBeUndefined();
  });
});

describe('⌘⏎: answered', () => {
  it('goes on to the next that waits, saying how it went, and keeps the one answered out', () => {
    const first = answered(sessions(A), none, 'A', 'sent.', NOW);
    expect(first).toMatchObject({ went: 'on', to: B, words: 'Queue A: sent.' });
    expect([...first.handled]).toEqual([['A', 10]]);
    // What was dealt with isn't changed in place: a render may still be reading it.
    expect(none.size).toBe(0);
    const second = answered(sessions(B), first.handled, 'B', 'Allowed it.', NOW);
    expect(second).toMatchObject({ went: 'on', to: C, words: 'Queue B: Allowed it.' });
    // ⌘] from C skips to D; from D the skipped one comes round again, the ones dealt with don't.
    expect(keyStep(sessions(C), second.handled, 'next', NOW).to).toBe(D);
    expect(keyStep(sessions(D), second.handled, 'next', NOW).to).toBe(C);
  });

  it('says so when nothing else waits, and it’s still dealt with', () => {
    const step = answered(card(D), new Map([['A', 10], ['B', 20], ['C', 30]]), 'D', 'sent.', NOW);
    expect(step.went).toBe('last');
    expect(step.to).toBeUndefined();
    expect(step.handled.get('D')).toBe(40);
    // The end of what waits says how it went.
    expect(step.words).toBe('Queue D: sent.');
  });

  it('leaves the window where you put it when the answer comes in after you moved on', () => {
    const step = answered(sessions(C), none, 'A', 'Allowed it.', NOW);
    expect(step).toMatchObject({ went: 'away' });
    expect(step.to).toBeUndefined();
    // And the session as it was: it comes round again unless the board shows it answered.
    expect(step.handled).toBe(none);
    expect(answered(sessions(null), none, 'A', 'sent.', NOW).went).toBe('away');
  });

  it('goes on from a session that doesn’t wait itself to the first that does', () => {
    expect(answered(card(W), none, 'W', 'sent.', NOW)).toMatchObject({ went: 'on', to: A, words: 'Queue W: sent.' });
  });

  it('takes one the list no longer has as dealt with now', () => {
    const gone: Shown = { key: 'G', title: 'The last one', seenable: false };
    const step = answered({ ...card(null), shown: gone }, none, 'G', 'sent.', NOW);
    expect(step).toMatchObject({ went: 'on', to: A, words: 'The last one: sent.' });
    expect(step.handled.get('G')).toBe(NOW);
  });
});

describe('a session that left what waits on you', () => {
  it('takes the window on from one that waited, saying what was done', () => {
    expect(left(sessions(B), none, 'B', 'archived', NOW)).toMatchObject({ went: 'on', to: C, words: 'Queue B: archived.' });
    expect(left(card(C), none, 'C', 'closed', NOW)).toMatchObject({ went: 'on', to: D, words: 'Queue C: closed.' });
    expect(left(card(A), none, 'A', 'marked seen', NOW)).toMatchObject({ went: 'on', to: B, words: 'Queue A: marked seen.' });
  });

  it('stays on a row that didn’t wait, and goes on where the session was all the window showed', () => {
    expect(leftGoesOn(true, true)).toBe(true);
    expect(leftGoesOn(false, true)).toBe(false);
    expect(leftGoesOn(false, false)).toBe(true);
    // Archiving down Sessions' old sessions is no step through the queue.
    const stays = left(sessions(W), none, 'W', 'archived', NOW);
    expect(stays).toMatchObject({ went: 'stay' });
    expect(stays.handled).toBe(none);
    // The notch and the quick panel have nothing left to show of it.
    expect(left(card(W), none, 'W', 'archived', NOW)).toMatchObject({ went: 'on', to: A, words: 'Queue W: archived.' });
  });

  it('says so when nothing else waits, and how the last one went, for the end of what waits', () => {
    expect(left(card(A, [A]), none, 'A', 'marked seen', NOW)).toMatchObject({ went: 'last', words: 'Queue A: marked seen.' });
    expect(left(card(W, []), none, 'W', 'archived', NOW)).toMatchObject({ went: 'last', words: 'Queue W: archived.' });
  });

  it('doesn’t keep a snoozed one as dealt with: it waits again when its time comes', () => {
    const step = left(sessions(A), none, 'A', 'snoozed', NOW);
    expect(step).toMatchObject({ went: 'on', to: B, words: 'Queue A: snoozed.' });
    expect(step.handled.has('A')).toBe(false);
    expect(left(card(A, [A]), none, 'A', 'snoozed', NOW).handled.has('A')).toBe(false);
    expect(left(sessions(A), none, 'A', 'archived', NOW).handled.has('A')).toBe(true);
    // Nor one set aside for its side conversation, which needs you again as it was once that's done.
    expect(left(sessions(B), none, 'B', 'set aside', NOW).handled.has('B')).toBe(false);
    // Nor one started, nor one that comes back by itself (a todo done, then reopened, its due day
    // the same time it had).
    expect(left(card(A), none, 'A', 'started', NOW).handled.has('A')).toBe(false);
    const todo = card(A);
    expect(left({ ...todo, shown: todo.shown && { ...todo.shown, comesBack: true } }, none, 'A', 'done', NOW).handled.has('A')).toBe(false);
  });

  it('moves nothing when it isn’t the one shown', () => {
    expect(left(card(B), none, 'A', 'archived', NOW)).toMatchObject({ went: 'away' });
  });

  it('still advances on archived already, even where non-waiting rows stay, without changing handled', () => {
    // ⇧⌘E on an archived session in Sessions (`leftStays: true`) advances to the first waiting row.
    const step = left(sessions(W), none, 'W', 'archived already', NOW);
    expect(step).toMatchObject({ went: 'on', to: A, words: 'Queue W: archived already.' });
    expect(step.handled).toBe(none);
    expect(step.handled.has('W')).toBe(false);
    // An existing `handled` entry from marking it done a moment ago isn't erased either.
    const kept: Handled = new Map([['W', 10]]);
    expect(left(card(W), kept, 'W', 'archived already', NOW).handled).toBe(kept);
    // With nothing else waiting, both Sessions and cards report `last`.
    expect(left(sessions(W, []), none, 'W', 'archived already', NOW)).toMatchObject({ went: 'last', words: 'Queue W: archived already.', handled: none });
    expect(left(card(W, []), none, 'W', 'archived already', NOW)).toMatchObject({ went: 'last', words: 'Queue W: archived already.', handled: none });
  });
});

describe('queue advance policy', () => {
  afterEach(() => setPlatform(null));
  const onDone = () => {};

  it('builds QueueAdvance only for waiting sessions in a queue, including the last waiting item', () => {
    expect(queueAdvance(undefined, onDone, true)).toBeUndefined();
    expect(queueAdvance({ waiting: true, next: { title: 'B' } }, undefined, true)).toBeUndefined();
    expect(queueAdvance({ waiting: false, next: { title: 'B' } }, onDone, true)).toBeUndefined();
    expect(queueAdvance({ waiting: true, next: { title: 'B' } }, onDone, true, true)).toBeUndefined();
    expect(queueAdvance({ waiting: true, next: { title: 'B' } }, onDone, true)).toEqual({ onDone, hasNext: true, promptsAdvance: true });
    expect(queueAdvance({ waiting: true, next: null }, onDone, true)).toEqual({ onDone, hasNext: false, promptsAdvance: true });
    expect(queueAdvance({ waiting: true, next: { title: 'B' } }, onDone, false)).toEqual({ onDone, hasNext: true, promptsAdvance: false });
  });

  it('advances on plain click only for discrete prompts in triage surfaces, and always on ⌘-click / Ctrl-click', () => {
    setPlatform('mac');
    const triage = { promptsAdvance: true };
    const workspace = { promptsAdvance: false };
    const plain = { metaKey: false, ctrlKey: false };
    const meta = { metaKey: true, ctrlKey: false };
    const ctrl = { metaKey: false, ctrlKey: true };

    expect(clickAdvances(undefined, meta, true)).toBe(false);
    expect(clickAdvances(triage, plain, true)).toBe(true);
    expect(clickAdvances(triage, plain, false)).toBe(false);
    expect(clickAdvances(triage, meta, false)).toBe(true);
    expect(clickAdvances(workspace, plain, true)).toBe(false);
    expect(clickAdvances(workspace, plain, false)).toBe(false);
    expect(clickAdvances(workspace, meta, true)).toBe(true);
    expect(clickAdvances(workspace, meta, false)).toBe(true);
    expect(clickAdvances(workspace, ctrl, true)).toBe(false);

    setPlatform('linux');
    expect(clickAdvances(workspace, ctrl, true)).toBe(true);
    expect(clickAdvances(workspace, meta, true)).toBe(false);
  });

  it('adds a platform-aware ⌘-click hint only when plain click stays by default', () => {
    setPlatform('mac');
    expect(advanceClickHint('Allow once', undefined, true)).toBe('Allow once');
    expect(advanceClickHint('Allow once', { hasNext: true, promptsAdvance: true }, true)).toBe('Allow once');
    expect(advanceClickHint('Allow once', { hasNext: true, promptsAdvance: false }, true)).toBe('Allow once · ⌘-click also goes on to the next');
    expect(advanceClickHint('Tell it no.', { hasNext: true, promptsAdvance: true }, false)).toBe('Tell it no. ⌘-click also goes on to the next');
    expect(advanceClickHint('Tell it no.', { hasNext: false, promptsAdvance: true }, false)).toBe('Tell it no. ⌘-click also ends the queue');
    // Sessions has no QueueEnd screen, so omit the hint when nothing is next.
    expect(advanceClickHint('Allow once', { hasNext: false, promptsAdvance: false }, true)).toBe('Allow once');
    expect(advanceClickHint(undefined, { hasNext: false, promptsAdvance: false }, true)).toBeUndefined();
    expect(advanceClickHint(undefined, { hasNext: false, promptsAdvance: true }, false)).toBe('⌘-click also ends the queue');

    setPlatform('linux');
    expect(advanceClickHint('Allow once', { hasNext: true, promptsAdvance: false }, true)).toBe('Allow once · Ctrl-click also goes on to the next');
  });
});
