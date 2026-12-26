// Side conversations as a window knows them (side.rs): what the engine last said of each
// session's, kept for every box showing that session. A side conversation is a question about a
// session answered by a throwaway copy of its conversation, while the session carries on,
// unaware; it has one at a time, and it lasts until it's closed. Codealong keeps what was asked
// and answered, so the closed ones can be read again: a session's box shows them (`showSides`),
// from the one list kept here (`useKept`), and its header, its row in Sessions and its
// `From “Side conversation”` cards name each, as the board lists them (`Board.sides`), a click
// showing one (`showSide`). One closed while its
// copy answers is among them, the copy answering what it was asked before it ends, and reads as
// it answers (`useClosing`). A question asked while one is read goes on in it (`beingRead`): it's
// the open one again, the copy told what was said in it, and the one open before is closed.
//
// Once one has answered all it was asked, its session waits on you for it, as for a turn that
// ended (board.rs `apply_side_answer`), and a window that comes to the session brings it up above
// the box (`useSideAnswer`), closed or not, once: put away, it stays away in every window and
// after the app restarts (`showAnswer`). The session keeps the answer until you see it, which one
// waiting on you for something else, a question it asked, can't be until that's answered: brought
// up by each window anew, a closed one put away kept coming back (2026-11-03).
//
// What shows above a session's box is the same in every window (`SideView`, kept in local
// storage, which they share), and so is whether the box is the side conversation's: a box in
// one window that sent to the session while another window's asked the copy once sent the
// session a question meant for the side (2026-10-06).
//
// A side conversation can pop out into a window of its own (kept.rs `pop_side`), which shows
// what would show above the box and has a box that only ever asks it. While it's out, nothing
// shows above the session's boxes, which are the session's again (`usePopped`).

import { useEffect, useLayoutEffect, useRef, useSyncExternalStore } from 'react';
import { onSide, onSideWindows, sideForget, sideGet, sidePast, sideWindow, sideWindows } from './api';
import { useLatest } from './latest';
import { errorText } from './report';
import { readStored, writeStored, type Codec } from './stored';
import type { Side, SideAnswer, SideGlance, SideKept, SideTurn } from './types';

const sides = new Map<string, Side>();
/** The side conversations closed while their copies answered, by id, as the engine last said, until
 *  they've answered: a new map whenever one changes, for `useClosing`. */
let closing: ReadonlyMap<string, Side> = new Map();
/** Recorded high-water mark for a closed or stopped side conversation, by id. Uses the
 *  engine's monotonic `rev` when present so stopping or unqueueing (which shrinks `turns`) never
 *  causes a reopened follow-up with the same or fewer turns to be dropped as stale; falls back to
 *  `turns.length` for older peers without `rev`. */
interface Stamp {
  turns: number;
  rev?: number;
}
const closedAt = new Map<string, Stamp>();
const stoppedAt = new Map<string, Stamp>();
const markOf = (side: Side): Stamp => ({ turns: side.turns.length, ...(side.rev ? { rev: side.rev } : {}) });
const newerStamp = (prev: Stamp | undefined, next: Stamp): Stamp => {
  if (!prev) return next;
  if (prev.rev && next.rev) return next.rev >= prev.rev ? next : prev;
  return { turns: Math.max(prev.turns, next.turns), ...(next.rev || prev.rev ? { rev: Math.max(prev.rev ?? 0, next.rev ?? 0) } : {}) };
};
/** Whether what's said of a side conversation was said at or before what `at` holds of it. */
function saidBefore(at: ReadonlyMap<string, Stamp>, side: Side): boolean {
  const mark = at.get(side.id);
  if (!mark) return false;
  if (mark.turns === Infinity) return true;
  if (mark.rev && side.rev) return side.rev <= mark.rev;
  return side.turns.length <= mark.turns;
}
const hearers = new Set<() => void>();
let listening = false;

const tell = () => {
  for (const hear of hearers) hear();
};

/** Hears of side conversations from the engine, once a window shows a session. */
function listen(): void {
  if (listening) return;
  listening = true;
  onSide(noteSide);
}

/** The sessions whose side conversations have windows of their own, as the engine last said. */
let popped: ReadonlySet<string> = new Set();
let hearingPopped = false;

/** Hears which side conversations are in windows of their own, once a window shows a session:
 *  what the engine says as one pops out or closes, and what it says now, unless it's said more
 *  since. */
function hearPopped(): void {
  if (hearingPopped) return;
  hearingPopped = true;
  let heard = 0;
  const take = (keys: string[]) => {
    popped = new Set(keys);
    tell();
  };
  onSideWindows((keys) => {
    heard += 1;
    take(keys);
  });
  const before = heard;
  sideWindows().then(
    (keys) => {
      if (heard === before) take(keys);
    },
    // None read: none out, until one pops out and the engine says so.
    () => {},
  );
}

/** Whether a session's side conversation is in a window of its own. */
export function usePopped(key: string): boolean {
  return useSyncExternalStore(subscribe, () => popped.has(key));
}

/** How many of its turns have ended: each is kept as it does. */
const ended = (side: Side | undefined) => (side ? side.turns.filter((t) => t.done).length : 0);

/** How often each session's side conversation has been told of here, so a read that answers
 *  after it was told of again is dropped (`readSide`). */
const toldOf = new Map<string, number>();

/** Takes what the engine says of a side conversation: one with no turns has ended. What's kept
 *  of it changed if a turn ended or it closed, so that's read again. */
export function noteSide(side: Side): void {
  toldOf.set(side.key, (toldOf.get(side.key) ?? 0) + 1);
  if (side.closed) return noteClosing(side);
  if (side.turns.length > 0 && saidBefore(closedAt, side)) return;
  const before = sides.get(side.key);
  if (side.turns.length > 0 && before?.id === side.id && before.rev && side.rev && side.rev < before.rev) return;
  // Asked again as it was read, one closed is the open one.
  if (side.turns.length > 0 && closing.has(side.id)) {
    const next = new Map(closing);
    next.delete(side.id);
    closing = next;
  }
  if (side.turns.length > 0) sides.set(side.key, side);
  else sides.delete(side.key);
  if (side.turns.length === 0 || before?.id !== side.id || ended(before) !== ended(side)) readKept(side.key);
  // A question being asked has its copy now, or the copy is gone: the engine says which. Told only
  // of the answer before it, it's on its way still.
  const view = viewOf(side.key);
  if (view?.kind === 'starting' && (!view.asks || side.turns.length === 0 || side.ended || side.turns.some((t) => t.question.trim() === view.asks?.trim() && !(t.at != null && t.at < view.at - ASKED_SLACK_MS)))) showSides(side.key, null);
  tell();
}

/** Takes what the engine says of one closed while its copy answered. Once it has answered, what's
 *  kept of it is what it said, until that's read again. */
function noteClosing(side: Side): void {
  if (saidBefore(stoppedAt, side)) return;
  const before = closing.get(side.id);
  if (before?.rev && side.rev && side.rev < before.rev) return;
  // Open again with a question more (or newer revision) since, as another window asked it.
  const open = sides.get(side.key);
  if (open?.id === side.id && (open.rev && side.rev ? open.rev > side.rev : open.turns.length > side.turns.length)) return;
  closedAt.set(side.id, newerStamp(closedAt.get(side.id), markOf(side)));
  // Closed in another window, its open copy may have come late, after the word that it's gone.
  if (sides.get(side.key)?.id === side.id) sides.delete(side.key);
  const next = new Map(closing);
  if (side.running) next.set(side.id, side);
  else {
    stoppedAt.set(side.id, newerStamp(stoppedAt.get(side.id), markOf(side)));
    next.delete(side.id);
    const list = kept.get(side.key);
    if (list) kept.set(side.key, list.map((k) => (k.id === side.id ? { ...k, turns: side.turns, answering: false } : k)));
  }
  closing = next;
  if (!side.running || ended(before) !== ended(side)) readKept(side.key);
  tell();
}

/** The side conversations closed while their copies answered, by id, each as far as it's got since
 *  this window heard of it: read as they answer, as the kept ones are. One closed before is
 *  answering in what's kept (`SideKept.answering`) until it's heard of here. */
export function useClosing(): ReadonlyMap<string, Side> {
  useEffect(listen, []);
  return useSyncExternalStore(subscribe, () => closing);
}

/** What a session's box shows in place of its open side conversation: the list of the ones
 *  kept, or one of them to read, or the question just asked (`starting`, at `at`), until the
 *  engine says its copy has started, which takes seconds on a busy Mac: its words (`asks`) show
 *  meanwhile. Null shows the open one, if there is one. Every window shows the same. */
export type SideView = { kind: 'list' } | { kind: 'past'; id: string; brought?: boolean } | { kind: 'starting'; at: number; asks?: string } | null;

/** Each session's view is an item of its own in local storage. */
const VIEW = 'codealong.sideview.';

/** How long a question waits for the engine to say its copy started before its box is the
 *  session's again: a window that quit while one was starting never hears. */
export const STARTING_MS = 2 * 60 * 1000;
/** How long before it was asked here a question's turn may say it was: another machine's clock. */
const ASKED_SLACK_MS = 60_000;

/** A view as it's kept: JSON. What doesn't read as one reads as none. */
export const viewCodec: Codec<SideView> = {
  parse: (raw) => {
    const v: unknown = JSON.parse(raw);
    if (typeof v !== 'object' || v === null) return undefined;
    const o = v as Record<string, unknown>;
    if (o.kind === 'list') return { kind: 'list' };
    if (o.kind === 'past' && typeof o.id === 'string') return o.brought === true ? { kind: 'past', id: o.id, brought: true } : { kind: 'past', id: o.id };
    if (o.kind === 'starting' && typeof o.at === 'number') return typeof o.asks === 'string' ? { kind: 'starting', at: o.at, asks: o.asks } : { kind: 'starting', at: o.at };
    return undefined;
  },
  format: (view) => (view ? JSON.stringify(view) : null),
};

/** The views read so far, by session: null for one read and found to be none. */
const views = new Map<string, SideView>();
let watching = false;

/** Takes another window's changes to the views: each is read again when next looked at. */
function watchViews(): void {
  if (watching || typeof window === 'undefined') return;
  watching = true;
  window.addEventListener('storage', (e) => {
    // No key: storage was cleared.
    if (e.key === null) views.clear();
    else if (e.key.startsWith(VIEW)) views.delete(e.key.slice(VIEW.length));
    else return;
    tell();
  });
}

function viewOf(key: string): SideView {
  if (!views.has(key)) views.set(key, readStored(VIEW + key, viewCodec, null));
  return views.get(key) ?? null;
}

/** Shows what's above a session's box, in every window. */
export function showSides(key: string, view: SideView): void {
  views.set(key, view);
  writeStored(VIEW + key, viewCodec, view);
  // Read again as they're shown: another window may have deleted one.
  if (view && view.kind !== 'starting') readKept(key);
  tell();
}

/** Shows one of a session's side conversations, as its row under the session or its line in the
 *  session's header asks: the open one above its box, or one kept to read there. Out in a window
 *  of its own, that window shows it and comes forward. */
export function showSide(key: string, side: Pick<SideGlance, 'id' | 'open'>): void {
  showSides(key, side.open ? null : { kind: 'past', id: side.id });
  // Up already, so it can't fail but for a window that's gone meanwhile, which the next
  // `side-windows` takes out of `popped`.
  if (popped.has(key)) void sideWindow(key, true).catch(() => {});
}

/** The closed one each session's side conversations last brought up, by when it answered, is an
 *  item of its own in local storage, as its view is: put away, it doesn't come back up in any
 *  window, nor once the app restarts. An open one needs none: it shows above the box by itself,
 *  and closing it says you've read it (side.rs `close`). */
const BROUGHT = 'codealong.sideanswer.';

/** When an answer came, as it's kept: milliseconds, written as they are. */
export const broughtCodec: Codec<number> = {
  parse: (raw) => {
    const at = Number(raw);
    return Number.isSafeInteger(at) && at > 0 ? at : undefined;
  },
  format: (at) => String(at),
};

/** The answer each session's side conversations last brought up in this window. */
const broughtUp = new Map<string, SideAnswer>();

/** Whether `answer` was brought up already, as `last` was here, or put away in any window. One
 *  open when it came up and closed since with nothing more asked, as the server's restart closes
 *  every open one, comes up again, closed: it no longer shows above the box by itself. */
function broughtBefore(key: string, answer: SideAnswer, last: SideAnswer | undefined): boolean {
  if (readStored(BROUGHT + key, broughtCodec, 0) >= answer.at) return true;
  if (!last) return false;
  return last.at > answer.at || (last.at === answer.at && (answer.open || !last.open));
}

/** Shows what a session waits on you for from its side conversations (`Session.sideAnswer`): the
 *  open one above its box, once in each window, or the one that answered, closed since, to read
 *  there (`brought`), once in whichever window comes to the session first, every window then
 *  showing it. Out in a window of its own, that window shows it and comes forward, leaving the
 *  keyboard where it is. */
export function showAnswer(key: string, answer: SideAnswer): void {
  if (broughtBefore(key, answer, broughtUp.get(key))) return;
  broughtUp.set(key, answer);
  if (!answer.open) writeStored(BROUGHT + key, broughtCodec, answer.at);
  showSides(key, answer.open ? null : { kind: 'past', id: answer.id, brought: true });
  // Asked, not read from `popped`, which a window just opened hasn't heard yet. Unanswered, it stays
  // where it is, and what shows there is the view just set.
  void sideWindows()
    .then((out) => (out.includes(key) ? sideWindow(key, false) : undefined))
    .catch(() => {});
}

/** Brings up what a session's side conversations answered as a window comes to the session: as it
 *  shows it, and as the window comes forward showing it. An answer from before then it hears of
 *  later counts too, however much later: a window put away stops following the board (Waiting.tsx),
 *  which catches up once it's back. Not one that comes in after: what's above the box is the same
 *  in every window, and you may be typing to the session in one. One closed that came up by itself
 *  goes once you've seen it, with `Session.sideAnswer`: left there, it would hold the box for good,
 *  and what you next typed would go to it. */
export function useSideAnswer(key: string, answer: SideAnswer | undefined): void {
  const latest = useLatest(answer);
  const came = useRef(0);
  useEffect(() => {
    const come = () => {
      came.current = Date.now();
      if (latest.current) showAnswer(key, latest.current);
    };
    come();
    window.addEventListener('focus', come);
    return () => window.removeEventListener('focus', come);
  }, [key, latest]);
  const at = answer?.at;
  useEffect(() => {
    if (latest.current && latest.current.at <= came.current) showAnswer(key, latest.current);
  }, [key, at, latest]);
  const seen = !answer;
  // Before it's drawn: seen while the session was elsewhere, it'd show for a moment and be gone.
  useLayoutEffect(() => {
    const view = viewOf(key);
    if (seen && view?.kind === 'past' && view.brought) showSides(key, null);
  }, [key, seen]);
}

/** The side conversation a question asked now goes on in rather than the open one: the one being
 *  read above the box, if one is (side.rs `Reading`). Asked there, a question is for what you
 *  read, not for a new copy that knows none of it (2026-10-25). */
export function beingRead(key: string): string | null {
  const view = viewOf(key);
  return view?.kind === 'past' ? view.id : null;
}

/** The side conversation above a session's box, whose questions and answers `/fork` typed there
 *  hands the copy (side.rs `fork_prompt`): the one being read, else the open one; none while the
 *  list of them shows. */
export function shownSide(key: string): string | null {
  const view = viewOf(key);
  if (view?.kind === 'list') return null;
  return beingRead(key) ?? sides.get(key)?.id ?? null;
}

/** The question `asks` goes to a session's side conversation: it shows there, and the box stays the
 *  side conversation's, while the engine starts the copy, in every window. */
export function startingSide(key: string, asks: string): void {
  showSides(key, { kind: 'starting', at: Date.now(), asks });
}

/** The engine took a question asked of a session's side conversation: it's among the turns of
 *  `side`, what it answered with, unless this window has been told of something newer. */
export function askedSide(key: string, side: Side | null): void {
  if (side?.rev) noteSide(side);
  if (viewOf(key)?.kind === 'starting') showSides(key, null);
}

/** A question that couldn't be asked: its box stays the side conversation's, with the open one
 *  above it, or with none open, the ones kept. */
export function notAsked(key: string): void {
  if (viewOf(key)?.kind !== 'starting') return;
  showSides(key, sides.has(key) ? null : { kind: 'list' });
}

export function useSideView(key: string): SideView {
  return useSyncExternalStore(subscribe, () => viewOf(key));
}

/** Whether a view gives a session's box to its side conversation: any, but a question's start
 *  only while it may still come. */
export function takesBox(view: SideView, now: number): boolean {
  return !!view && (view.kind !== 'starting' || now - view.at < STARTING_MS);
}

/** Whether anything of a session's side conversations shows above its box, in this window and
 *  every other: the open one (answering or ended), the list, one being read, or a question
 *  starting one. While it does, what's typed in the box is for the side conversation, as Codex's
 *  `/side` takes its box until you go back. Not while it's in a window of its own, whose box
 *  asks it. */
export function useAside(key: string): boolean {
  return useSyncExternalStore(subscribe, () => !popped.has(key) && (sides.has(key) || takesBox(viewOf(key), Date.now())));
}

/** The side conversations kept for each session this window has shown, the latest first. */
const kept = new Map<string, SideKept[]>();
const NONE: SideKept[] = [];
/** The latest read asked for, by session: an earlier one that answers late is dropped. */
const reads = new Map<string, number>();

/** Reads what's kept for a session again. */
export function readKept(key: string): void {
  const read = (reads.get(key) ?? 0) + 1;
  reads.set(key, read);
  const told = toldOf.get(key) ?? 0;
  sidePast(key).then(
    (list) => {
      if (reads.get(key) !== read) return;
      kept.set(key, list);
      // Unless it was told of meanwhile, which is newer than the read.
      if ((toldOf.get(key) ?? 0) === told) answeredSince(key, list);
      tell();
    },
    () => {},
  );
}

/** Lets go of the session's ones closed while their copies answered that what's kept says have
 *  answered, or has no more: another machine's may have, while the two weren't connected, with
 *  nothing told of it here. Every one still answering is kept as answering (side.rs `past`). */
function answeredSince(key: string, list: SideKept[]): void {
  const done = [...closing.values()].filter((c) => c.key === key && !list.some((k) => k.id === c.id && k.answering));
  if (done.length === 0) return;
  const next = new Map(closing);
  for (const c of done) {
    stoppedAt.set(c.id, newerStamp(stoppedAt.get(c.id), markOf(c)));
    next.delete(c.id);
  }
  closing = next;
}

/** The side conversations kept for a session, the latest first: the open one too, as far as it's
 *  been answered. The same list for whatever shows it (the session's header, its box). */
export function useKept(key: string): SideKept[] {
  useEffect(() => {
    listen();
    readKept(key);
  }, [key]);
  return useSyncExternalStore(subscribe, () => kept.get(key) ?? NONE);
}

/** Closes a side conversation: it's gone from every box at once, and the engine told (`close`, a
 *  session's or a PR's), whose copy answers what it was asked before it ends, read meanwhile as
 *  the kept ones are (`useClosing`). What was said is kept. Closing one here can't fail
 *  (side.rs); one on another machine that didn't hear it is still open there, so it's back above
 *  the box as that machine has it, and `failed` hears why. */
export function endSide(key: string, close: (key: string) => Promise<void>, failed?: (why: string) => void): void {
  const side = sides.get(key);
  if (!side) return;
  const was = closedAt.get(side.id);
  closedAt.set(side.id, newerStamp(was, markOf(side)));
  noteSide({ id: side.id, key, turns: [], running: false, ended: true });
  close(key).catch((e: unknown) => {
    if (was === undefined) closedAt.delete(side.id);
    else closedAt.set(side.id, was);
    noteSide(side);
    readSide(key);
    failed?.(errorText(e));
  });
}

/** Forgets a kept side conversation, or stops one closed and still answering: it's off the list
 *  at once. */
export function forgetSide(key: string, id: string): void {
  kept.set(
    key,
    (kept.get(key) ?? NONE).filter((k) => k.id !== id),
  );
  stoppedAt.set(id, { turns: Infinity, rev: Infinity });
  if (closing.has(id)) {
    const next = new Map(closing);
    next.delete(id);
    closing = next;
  }
  tell();
  const again = () => readKept(key);
  sideForget(key, id).then(again, again);
}

/** A kept side conversation in a line: its first question. */
export function keptLine(kept: SideKept): string {
  return kept.turns[0]?.question.split('\n')[0].trim() ?? '';
}

function subscribe(hear: () => void): () => void {
  watchViews();
  hearPopped();
  hearers.add(hear);
  return () => {
    hearers.delete(hear);
  };
}

/** Reads a session's side conversation again, as the engine has it now, unless it's told of it
 *  meanwhile, which is newer. One on another machine may have gone on, or closed, while the two
 *  weren't connected, with nothing told of it here. */
function readSide(key: string): void {
  const before = toldOf.get(key) ?? 0;
  sideGet(key).then(
    (side) => {
      if ((toldOf.get(key) ?? 0) !== before) return;
      const had = sides.get(key);
      if (side) noteSide(side);
      else if (had) noteSide({ id: had.id, key, turns: [], running: false, ended: true });
    },
    // Unread, it shows as it was told of.
    () => {},
  );
}

/** Whether a session's open side conversation is answering, as the engine last told this window,
 *  which a session set aside waits on (board.rs `aside_holds`; one closed as it answers doesn't
 *  count). Read as it's asked, for a key pressed now (useWaitingQueue.ts): a window hears of side
 *  conversations apart from its board. */
export function sideAnswering(key: string): boolean {
  return !!sides.get(key)?.running;
}

/** Whether a session's side conversation is answering (`sideAnswering`), as it changes. */
export function useSideAnswering(key: string | undefined): boolean {
  useEffect(listen, []);
  return useSyncExternalStore(subscribe, () => (key ? sideAnswering(key) : false));
}

/** Whether the side conversation currently shown for `key` is answering (the open one, or a
 *  closed one being read while it answers), with `from` naming that closed one for `sideStop`. */
export function useSideRunning(key: string): { running: boolean; from: string | null } {
  useEffect(listen, []);
  const openRunning = useSyncExternalStore(subscribe, () => !!sides.get(key)?.running);
  const view = useSyncExternalStore(subscribe, () => viewOf(key));
  const closingMap = useSyncExternalStore(subscribe, () => closing);
  const past = useSyncExternalStore(subscribe, () => kept.get(key) ?? NONE);
  if (view?.kind === 'list') return { running: false, from: null };
  if (view?.kind === 'past') {
    const answering = closingMap.has(view.id) || past.some((k) => k.id === view.id && k.answering);
    return answering ? { running: true, from: view.id } : { running: false, from: null };
  }
  return { running: openRunning, from: null };
}

/** A session's side conversation, as it's asked and answered; null when it has none. Read as a
 *  window shows the session: one begun before, or one gone on elsewhere. */
export function useSide(key: string): Side | null {
  useEffect(() => {
    listen();
    readSide(key);
  }, [key]);
  return useSyncExternalStore(subscribe, () => sides.get(key) ?? null);
}

/** The open side conversation and the ones kept for `key`, as this window knows them, reading them
 *  once when nothing has read them for `key` yet. For links to a session's side conversations
 *  inside its thread (MessageCard.tsx), avoiding duplicate reads alongside `SideStrip`. */
export function useKnownSides(key: string): { open: Side | null; kept: readonly SideKept[] } {
  useEffect(() => {
    listen();
    if (!sides.has(key) && !toldOf.has(key)) readSide(key);
    if (!kept.has(key) && !reads.has(key)) readKept(key);
  }, [key]);
  const open = useSyncExternalStore(subscribe, () => sides.get(key) ?? null);
  const past = useSyncExternalStore(subscribe, () => kept.get(key) ?? NONE);
  return { open, kept: past };
}

export type SideTarget = { kind: 'side'; id: string; open: boolean; question: string } | { kind: 'list' };

/** Which side conversation a `From “Side conversation”` message came from, to link to: by its
 *  id (`fromSide`) where the message gave one (none if it was forgotten), else for older messages
 *  without one, the side conversation started most recently at or before the message's time `at`
 *  (none if every known one started after `at`), or when `at` is unknown (0), the only one or the
 *  list when more than one exists. */
export function sideForMessage(open: Side | null, kept: readonly SideKept[], fromSide: string | undefined, at: number): SideTarget | null {
  const firstLine = (q: string | undefined) => q?.split('\n')[0].trim() ?? '';
  if (fromSide) {
    if (open?.id === fromSide) return { kind: 'side', id: open.id, open: true, question: firstLine(open.turns[0]?.question) };
    const hit = kept.find((k) => k.id === fromSide);
    return hit ? { kind: 'side', id: hit.id, open: false, question: keptLine(hit) } : null;
  }
  // Combine kept and open (an open one whose first turn hasn't finished yet isn't in `kept`).
  const all: { id: string; open: boolean; startedAt: number; question: string }[] = kept.map((k) => ({
    id: k.id,
    open: open?.id === k.id,
    startedAt: k.startedAt,
    question: keptLine(k),
  }));
  if (open && !all.some((s) => s.id === open.id)) {
    all.push({ id: open.id, open: true, startedAt: open.turns[0]?.at ?? 0, question: firstLine(open.turns[0]?.question) });
  }
  if (all.length === 0) return null;
  if (at > 0) {
    let best: (typeof all)[number] | null = null;
    for (const s of all) {
      if (s.startedAt > 0 && s.startedAt <= at && (!best || s.startedAt > best.startedAt)) best = s;
    }
    return best ? { kind: 'side', id: best.id, open: best.open, question: best.question } : null;
  }
  if (all.length === 1) return { kind: 'side', id: all[0].id, open: all[0].open, question: all[0].question };
  return { kind: 'list' };
}

/** Where a turn that hasn't its answer yet stands. `current` is the turn the copy is on, which
 *  shows the working line (ui/Working.tsx `WorkingLine`) until it's answered: otherwise a tool
 *  the copy runs, or minutes of thought, are all that shows of it, and it doesn't read as
 *  working. Its `word` says it reads the conversation until it has done or said anything, the
 *  line's own words after. The ones after it wait their turn. */
export type TurnState = { kind: 'working'; word?: string } | { kind: 'waits'; words: string } | null;

export function turnState(turn: SideTurn, current: boolean): TurnState {
  if (turn.done) return null;
  if (!current) return { kind: 'waits', words: 'Queued' };
  const begun = turn.answer || turn.tool || (turn.tools?.length ?? 0) > 0;
  return begun ? { kind: 'working' } : { kind: 'working', word: 'Reading the conversation' };
}
