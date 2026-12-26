// What the engine pushes the windows of each board (windowfeed.rs): the first whole, then only
// what changed since the board before, which is put back together here into the whole board. A
// push for a board other than the one a window has (one it missed, or one from before it
// listened) can't be put together: the window reads the board whole instead.

import type { Board, BotItem, Lane, PrItem, ScheduleItem, Session, Todo } from './types';

/** A lane without its sessions. */
type LaneHead = Omit<Lane, 'sessions'>;

/** What changed on an existing item of a list sent field by field (`botPatches`, `schedulePatches`). */
export type ItemPatch<T> = {
  /** Fields of the item that changed, or appeared. */
  fields?: Partial<T>;
  /** Fields the item no longer has. */
  gone?: string[];
};

export type BoardPush =
  | { rev: number; full: Board }
  | {
      rev: number;
      /** The board this changes. */
      base: number;
      /** The board's own fields that changed, but its lanes, PRs, schedules, todos and bots. */
      fields?: Partial<Board>;
      /** Fields the board no longer has. */
      gone?: string[];
      /** Every lane's id, in order, when that changed. */
      laneOrder?: string[];
      /** Lanes that changed, without their sessions. */
      lanes?: LaneHead[];
      /** Each session's key, in order, for the lanes where that changed. */
      sessionsOf?: Record<string, string[]>;
      /** Sessions that changed, by their lane's id. */
      sessions?: Record<string, Session[]>;
      /** Every PR's key, in order, when that changed. */
      prOrder?: string[];
      /** PRs that changed; the schedules, todos and bots below go the same way (windowfeed.rs `LISTS`). */
      prs?: PrItem[];
      scheduleOrder?: string[];
      schedules?: ScheduleItem[];
      /** Schedules already sent that changed only in some fields, keyed by id. */
      schedulePatches?: Record<string, ItemPatch<ScheduleItem>>;
      todoOrder?: string[];
      todos?: Todo[];
      botOrder?: string[];
      bots?: BotItem[];
      /** Bots already sent that changed only in some fields, keyed by id. */
      botPatches?: Record<string, ItemPatch<BotItem>>;
    };

/** The board `push` makes of `prev`, or null when it can't be made from `prev` (it changes
 *  another board, or names a session, PR, schedule, todo or bot `prev` doesn't have). Lanes,
 *  sessions, PRs, schedules, todos and bots that didn't change — and unchanged fields on patched
 *  schedules and bots — are `prev`'s own objects. */
export function applyPush(prev: Board | null, push: BoardPush): Board | null {
  if ('full' in push) return push.full;
  if (!prev || (prev.rev ?? 0) !== push.base) return null;
  const lanes = lanesOf(prev.lanes, push);
  const prs = listOf(prev.prs, push.prOrder, push.prs, (p) => p.key);
  const schedules = listOf(prev.schedules, push.scheduleOrder, push.schedules, (s) => s.id, push.schedulePatches);
  const todos = listOf(prev.todos, push.todoOrder, push.todos, (t) => t.id);
  const bots = listOf(prev.bots, push.botOrder, push.bots, (b) => b.id, push.botPatches);
  if (!lanes || prs === null || schedules === null || todos === null || bots === null) return null;
  const next = { ...prev, ...push.fields, rev: push.rev, lanes };
  // A list the board doesn't have stays missing, not written in as undefined.
  if (prs) next.prs = prs;
  if (schedules) next.schedules = schedules;
  if (todos) next.todos = todos;
  if (bots) next.bots = bots;
  for (const name of push.gone ?? []) delete (next as Record<string, unknown>)[name];
  return next;
}

function lanesOf(prev: Lane[], push: Exclude<BoardPush, { full: Board }>): Lane[] | null {
  if (!push.laneOrder && !push.lanes && !push.sessionsOf && !push.sessions) return prev;
  const was = new Map(prev.map((l) => [l.id, l]));
  const heads = new Map((push.lanes ?? []).map((h) => [h.id, h]));
  const out: Lane[] = [];
  for (const id of push.laneOrder ?? prev.map((l) => l.id)) {
    const old = was.get(id);
    const head = heads.get(id);
    const keys = push.sessionsOf?.[id];
    const changed = push.sessions?.[id];
    if (!head && !keys && !changed) {
      if (!old) return null;
      out.push(old);
      continue;
    }
    const sessions = sessionsOf(old?.sessions ?? [], keys, changed);
    const lane = head ?? old;
    if (!sessions || !lane) return null;
    out.push({ ...lane, sessions });
  }
  return out;
}

function sessionsOf(prev: Session[], keys: string[] | undefined, changed: Session[] | undefined): Session[] | null {
  const fresh = new Map((changed ?? []).map((s) => [s.key, s]));
  if (!keys) return prev.map((s) => fresh.get(s.key) ?? s);
  const had = new Map(prev.map((s) => [s.key, s]));
  const out: Session[] = [];
  for (const key of keys) {
    const s = fresh.get(key) ?? had.get(key);
    if (!s) return null;
    out.push(s);
  }
  return out;
}

function applyItemPatch<T extends object>(old: T, patch: ItemPatch<T>, expectedKey: string, keyOf: (item: T) => string): T | null {
  if (!patch || typeof patch !== 'object' || Array.isArray(patch)) return null;
  if (patch.fields !== undefined && (typeof patch.fields !== 'object' || patch.fields === null || Array.isArray(patch.fields))) return null;
  if (patch.gone !== undefined && !Array.isArray(patch.gone)) return null;
  const next = { ...old, ...patch.fields } as Record<string, unknown>;
  for (const name of patch.gone ?? []) delete next[name];
  const item = next as T;
  return keyOf(item) === expectedKey ? item : null;
}

/** One of the board's lists sent an item at a time (and for bots and schedules, field by field
 *  once an item has been sent): `prev` with the items that `changed` or `patches` update in place
 *  of its own, in the new `order` when there is one; null when the order names an item neither
 *  has, a patch names an item `prev` doesn't have or collides with a whole item, or an item comes
 *  without an order that `prev` doesn't have (the engine sends the order whenever its keys change,
 *  so `prev` isn't the list the push changes). A list `prev` doesn't have stays missing until a
 *  push sends it. */
function listOf<T extends object>(prev: T[], order: string[] | undefined, changed: T[] | undefined, keyOf: (item: T) => string, patches?: Record<string, ItemPatch<T>>): T[] | null;
function listOf<T extends object>(prev: T[] | undefined, order: string[] | undefined, changed: T[] | undefined, keyOf: (item: T) => string, patches?: Record<string, ItemPatch<T>>): T[] | undefined | null;
function listOf<T extends object>(prev: T[] | undefined, order: string[] | undefined, changed: T[] | undefined, keyOf: (item: T) => string, patches?: Record<string, ItemPatch<T>>): T[] | undefined | null {
  const patchEntries = patches ? Object.entries(patches) : [];
  if (!order && !changed?.length && !patchEntries.length) return prev;
  const fresh = new Map((changed ?? []).map((item) => [keyOf(item), item]));
  if (fresh.size !== (changed?.length ?? 0)) return null;
  const patchMap = new Map(patchEntries);
  const had = new Map((prev ?? []).map((item) => [keyOf(item), item]));
  if (had.size !== (prev?.length ?? 0)) return null;
  for (const key of patchMap.keys()) if (!had.has(key) || fresh.has(key)) return null;
  if (!order) {
    for (const key of fresh.keys()) if (!had.has(key)) return null;
  } else if (new Set(order).size !== order.length) return null;
  const keys = order ?? (prev ?? []).map(keyOf);
  const out: T[] = [];
  for (const key of keys) {
    const replaced = fresh.get(key);
    if (replaced) {
      fresh.delete(key);
      out.push(replaced);
      continue;
    }
    const patch = patchMap.get(key);
    if (patch) {
      patchMap.delete(key);
      const old = had.get(key);
      if (!old) return null;
      const patched = applyItemPatch(old, patch, key, keyOf);
      if (!patched) return null;
      out.push(patched);
      continue;
    }
    const kept = had.get(key);
    if (!kept) return null;
    out.push(kept);
  }
  if (patchMap.size > 0 || fresh.size > 0) return null;
  return out;
}

/** A window's pushes put together: the board the next one changes, and every board handed on
 *  as it comes. A push it can't put together has the board read whole; pushes that come
 *  meanwhile wait for it, and the ones it doesn't already have change it once it's in. */
export class Pushes {
  private board: Board | null = null;
  /** The newest board handed on, by its rev. */
  private handed = -1;
  private reading = false;
  private held: BoardPush[] = [];

  constructor(
    private readonly read: () => Promise<Board>,
    private readonly hand: (board: Board) => void,
  ) {}

  /** A board the window read whole: what the next push changes, unless one newer is here. */
  saw(board: Board): void {
    if (!this.board || (board.rev ?? 0) >= (this.board.rev ?? 0)) this.board = board;
  }

  take(push: BoardPush): void {
    if (this.reading) {
      this.held.push(push);
      return;
    }
    const board = this.board;
    // Here already, read whole before its push came: handed on now if it wasn't.
    if (board && push.rev <= (board.rev ?? 0)) {
      this.handOn(board);
      return;
    }
    const next = applyPush(board, push);
    if (next) {
      this.board = next;
      this.handOn(next);
    } else this.readWhole(push);
  }

  private handOn(board: Board): void {
    if ((board.rev ?? 0) <= this.handed) return;
    this.handed = board.rev ?? 0;
    this.hand(board);
  }

  private readWhole(push: BoardPush): void {
    this.reading = true;
    this.held = [push];
    this.read().then(
      (whole) => {
        this.reading = false;
        this.saw(whole);
        const held = this.held;
        this.held = [];
        // Read after they were sent, so it's at least as new as they are, but for any that
        // came after it went out.
        for (const p of held) {
          if (this.reading) this.held.push(p);
          else this.take(p);
        }
        if (this.board) this.handOn(this.board);
      },
      // What came meanwhile that fits the board here still goes on (a whole board always does),
      // without reading again; the next push that doesn't fit tries again.
      () => {
        this.reading = false;
        const held = this.held;
        this.held = [];
        for (const p of held) {
          if (this.board && p.rev <= (this.board.rev ?? 0)) continue;
          this.board = applyPush(this.board, p) ?? this.board;
        }
        if (this.board) this.handOn(this.board);
      },
    );
  }
}
