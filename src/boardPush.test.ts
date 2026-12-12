import { describe, expect, it, vi } from 'vitest';
import { applyPush, Pushes, type BoardPush } from './boardPush';
import type { Board } from './types';
// What the engine pushes for a run of boards, each with the board a window should have once it's
// put together: written by windowfeed.rs `pushes_fixture_is_current`, so the two sides agree.
import fixture from './testing/boardPushes.json';

const run = fixture as unknown as { push: BoardPush; board: Board }[];

describe('applyPush', () => {
  it('puts together each board the engine pushed', () => {
    let board: Board | null = null;
    for (const [i, { push, board: expected }] of run.entries()) {
      board = applyPush(board, push);
      expect(board, `push ${i}`).toEqual(expected);
    }
  });

  it('keeps what didn’t change as the same objects', () => {
    const first = applyPush(null, run[0].push)!;
    const second = applyPush(first, run[1].push)!;
    // One session in the first lane changed; the other lane, and the PRs, are the same objects.
    expect(second.lanes[1]).toBe(first.lanes[1]);
    expect(second.lanes[0].sessions[0]).toBe(first.lanes[0].sessions[0]);
    expect(second.lanes[0].sessions[1]).not.toBe(first.lanes[0].sessions[1]);
    expect(second.prs).toBe(first.prs);
    expect(second.schedules).toBe(first.schedules);
    expect(second.todos).toBe(first.todos);
    expect(second.bots).toBe(first.bots);
  });

  it('takes schedules, todos and bots an item at a time, keeping the rest', () => {
    let board: Board | null = null;
    for (const { push } of run.slice(0, 5)) board = applyPush(board, push);
    const before = board!;
    const after = applyPush(before, run[5].push)!;
    // One schedule's check moved it on: the other is the same object.
    expect(after.schedules![0]).toBe(before.schedules![0]);
    expect(after.schedules![1]).not.toBe(before.schedules![1]);
    // A todo came first and one changed; the one that didn't is kept.
    expect(after.todos.map((t) => t.id)).toEqual(['t-3', 't-1', 't-2']);
    expect(after.todos[2]).toBe(before.todos[1]);
    // One bot's next run moved on: the other is the same object.
    expect(after.bots![0]).toBe(before.bots![0]);
    expect(after.bots![1]).not.toBe(before.bots![1]);
  });

  it('can’t order a schedule, todo or bot the board doesn’t have', () => {
    const first = applyPush(null, run[0].push)!;
    expect(applyPush(first, { rev: 2, base: first.rev ?? 0, todoOrder: ['nowhere'] })).toBeNull();
    expect(applyPush(first, { rev: 2, base: first.rev ?? 0, scheduleOrder: ['nowhere'] })).toBeNull();
    expect(applyPush(first, { rev: 2, base: first.rev ?? 0, botOrder: ['nowhere'] })).toBeNull();
  });

  it('can’t take an item without an order that the board doesn’t have, rather than drop it', () => {
    const first = applyPush(null, run[0].push)!;
    const base = first.rev ?? 0;
    expect(applyPush(first, { rev: 2, base, todos: [{ ...first.todos[0], id: 'nowhere' }] })).toBeNull();
    const { schedules, bots, ...without } = first;
    expect(applyPush(without, { rev: 2, base, schedules: [schedules![0]] })).toBeNull();
    expect(applyPush(without, { rev: 2, base, bots: [bots![0]] })).toBeNull();
  });

  it('takes a list emptied, or an item gone from it', () => {
    let board: Board | null = null;
    for (const { push } of run.slice(0, 6)) board = applyPush(board, push);
    const before = board!;
    const base = before.rev ?? 0;
    const fewer = applyPush(before, { rev: base + 1, base, todoOrder: ['t-2'] })!;
    expect(fewer.todos).toEqual([before.todos[2]]);
    expect(fewer.todos[0]).toBe(before.todos[2]);
    const none = applyPush(fewer, { rev: base + 2, base: base + 1, scheduleOrder: [], todoOrder: [], botOrder: [] })!;
    expect(none.todos).toEqual([]);
    expect(none.schedules).toEqual([]);
    expect(none.bots).toEqual([]);
  });

  it('leaves a list the board doesn’t have missing', () => {
    const { schedules: _, ...without } = applyPush(null, run[0].push)!;
    const next = applyPush(without, run[1].push)!;
    expect('schedules' in next).toBe(false);
    expect(next.lanes[0].sessions[1].key).toBe('claude:a:2');
  });

  it('can’t change a board it isn’t for', () => {
    const first = applyPush(null, run[0].push)!;
    expect(applyPush(first, run[2].push)).toBeNull();
    expect(applyPush(null, run[1].push)).toBeNull();
  });

  it('can’t name a session the board doesn’t have', () => {
    const first = applyPush(null, run[0].push)!;
    const push = { rev: 2, base: first.rev ?? 0, sessionsOf: { [first.lanes[0].id]: ['nowhere'] } };
    expect(applyPush(first, push)).toBeNull();
  });
});

describe('Pushes', () => {
  const pushes = (read: () => Promise<Board>) => {
    const handed: (number | undefined)[] = [];
    return { p: new Pushes(read, (b) => handed.push(b.rev)), handed };
  };
  const board = (i: number) => run[i].board;

  it('hands on each board as its push comes', () => {
    const read = vi.fn(() => Promise.resolve(board(5)));
    const { p, handed } = pushes(read);
    for (const { push } of run) p.take(push);
    expect(handed).toEqual(run.map((r) => r.board.rev));
    expect(read).not.toHaveBeenCalled();
  });

  it('starts from a board read whole, and hands it on when its push comes', () => {
    const { p, handed } = pushes(() => Promise.reject(new Error('not asked')));
    p.saw(board(2));
    p.take(run[2].push);
    p.take(run[3].push);
    expect(handed).toEqual([board(2).rev, board(3).rev]);
  });

  it('reads the board whole for a push it can’t put together, and goes on from it', async () => {
    let answer: (b: Board) => void = () => {};
    const read = vi.fn(() => new Promise<Board>((resolve) => (answer = resolve)));
    const { p, handed } = pushes(read);
    p.saw(board(0));
    // The push for board 2 is missed.
    p.take(run[2].push);
    expect(read).toHaveBeenCalledTimes(1);
    // Pushes that come meanwhile wait for the read.
    p.take(run[3].push);
    p.take(run[4].push);
    expect(handed).toEqual([]);
    // The read has board 3, handed on as it comes; board 4's push changes it.
    answer(board(3));
    await Promise.resolve();
    await Promise.resolve();
    expect(handed).toEqual([board(3).rev, board(4).rev]);
    expect(read).toHaveBeenCalledTimes(1);
    p.take(run[5].push);
    expect(handed).toEqual([board(3).rev, board(4).rev, board(5).rev]);
  });

  it('takes a whole board that came while a read failed', async () => {
    let fail: (e: Error) => void = () => {};
    const read = vi.fn(() => new Promise<Board>((_, reject) => (fail = reject)));
    const { p, handed } = pushes(read);
    p.saw(board(0));
    p.take(run[2].push);
    // The engine starts over, as at a launch: its first push is whole.
    const whole = { ...board(4), rev: 9 };
    p.take({ rev: 9, full: whole });
    p.take({ rev: 10, base: 9, fields: { loading: false } });
    fail(new Error('no answer'));
    await Promise.resolve();
    await Promise.resolve();
    expect(handed).toEqual([10]);
    expect(read).toHaveBeenCalledTimes(1);
  });

  it('hands on a board once, however many times its push is heard', () => {
    const { p, handed } = pushes(() => Promise.reject(new Error('not asked')));
    p.take(run[0].push);
    p.take(run[0].push);
    p.take(run[1].push);
    p.take(run[1].push);
    expect(handed).toEqual([board(0).rev, board(1).rev]);
  });
});
