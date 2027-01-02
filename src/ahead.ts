// Changes you make that the engine takes a moment to show: sessions marked seen or unread, snoozed,
// set aside for their side conversations, quieted, moved to the top, labelled, archived, renamed, sent a message or let go on past a call they waited on, reviews asked
// of you snoozed, and PRs reviewed or merged.
// The engine takes them in its own loop, which waits behind scans and git on a
// busy Mac (half a second typically, seconds at worst), and only then does every window get a
// board that shows them. So each window shows a change at once, on top of the board it has, and
// tells the other windows (the `ahead` event): the bar's pill goes as you mark its session seen in
// the peek, and the main window shows the session working as you send it something from the bar.
//
// A seen, unread, snooze, set aside, quiet, move to the top, label, archive, rename or merge goes once a board at least as new as the one the engine says
// shows it arrives. Going by whether the board looks right instead would hide a session that turned unread
// again a moment later. One the engine turns down goes at once, and the caller says why.
//
// A merge shows as you confirm it, before GitHub has done it, and goes back with why if GitHub
// refuses it; once it has, the engine shows the PR merged at once (ghpoll.rs `on_merged`). Merge
// and done shows its session done with it, as Mark as done does. A review you submit takes the PR out of what waits on your review the same way, any verdict, as
// GitHub and the engine do (ghpoll.rs `on_approved`).
//
// An answer that lets a session go on (a call allowed, questions answered, a deny with words for
// it to go on with) shows it working as you give it, until the board shows it no longer waits on
// that call: the engine has no board for it, since the session's harness says it went on only
// once it has. After a plain deny some agents end the turn and others carry on, which only the
// engine knows, so that waits.
//
// A message waits for any other on its way to the same session, so they arrive in order. The box
// clears as you send, the thread shows the message as sending, then sent, until it has read it
// back from the session's record (inRecord.ts), however long after the board shows the session
// took it: gone sooner, it would show nowhere. The session shows as working meanwhile, until the
// board shows it working or on to what came after (aheadModel.ts `holdsWorking`). What you say with
// an answer to what it waits on (`answerAhead`) and the prompt a new session was started with
// (`startedAhead`) show in the thread the same way. A message that
// doesn't go is back in the box with why, with any sent after it. One that its harness holds
// until the session's turn ends shows as queued for as long as it waits: while the board lists
// the id its send said it went under (`Session.queued`, the Codex app's queue), or where the
// board doesn't list what's held, while something held came after it (`Session.queuedAt`).
// One sent into the turn from there (Send now on it, `steerAhead`) shows in its place as a message
// sent, until the record has it. One that went but that nothing shows the session took says so in
// the thread.

import { useSyncExternalStore } from 'react';
import { archiveSession, asideSessions, botSettings, deliverToBot, emitAhead, labelSessions, loudSessions, markSeen, markUnread, mergePr, onAhead, perfMark, quietSessions, raiseSessions, renameSession, resumeSession, reviewPr, sendToSession, sessionAnswer, sessionDone, sessionSteer, sessionUnqueue, sessionUseHeld, setSessionAcceptAll, snoozeReviews, snoozeSessions, urgentSessions, windowLabel, type Done, type HelpersChosen, type MergeDone } from './api';
import { readDraft, restoreDraft } from './drafts';
import { nameShown, sendsAllHeld } from './harness';
import { onlyScheduleAsks, stuckMidTurn, waitsOnYou } from './lanes';
import type { AnswerResult, Answers, Label, MergeOp, PrItem, Question, QueuedMessage, ResumeIn, Reviewed, Sent, Session, SnoozeWake, Verdict } from './types';
import { recorded, settled, startsTurn, type Ahead, type Change, type View } from './aheadModel';

export * from './aheadModel';

/* ---- This window's changes ---- */

type Event = { from: string; put?: Ahead; drop?: string };

const me = windowLabel() ?? 'page';
let all: Ahead[] = [];
let view: View = { boardAt: null, find: () => undefined };
const listeners = new Set<() => void>();
let seq = 0;
let timer: number | null = null;
let hearing = false;

function publish(next: Ahead[]): void {
  if (next === all) return;
  all = next;
  for (const l of listeners) l();
  // Changes go with time too, so the clock runs while there are any.
  if (all.length > 0 && timer == null && typeof window !== 'undefined') timer = window.setInterval(() => settle(), 1000);
  if (all.length === 0 && timer != null) {
    window.clearInterval(timer);
    timer = null;
  }
}

/** Only what every window shares: each reads the board for itself. */
function shared(a: Ahead): Ahead {
  return { id: a.id, change: a.change, at: a.at, doneAt: a.doneAt, shownAt: a.shownAt, ...(a.queuedAs != null && { queuedAs: a.queuedAs }) };
}

function put(a: Ahead, tell: boolean): void {
  const i = all.findIndex((x) => x.id === a.id);
  const kept = i < 0 ? a : { ...all[i], ...shared(a) };
  publish(i < 0 ? [...all, kept] : all.map((x, j) => (j === i ? kept : x)));
  settle();
  if (tell) emitAhead<Event>({ from: me, put: shared(a) });
}

function drop(id: string, tell: boolean): void {
  if (all.some((x) => x.id === id)) publish(all.filter((x) => x.id !== id));
  if (tell) emitAhead<Event>({ from: me, drop: id });
}

function settle(now = Date.now()): void {
  let changed = false;
  const next: Ahead[] = [];
  for (const a of all) {
    const s = settled(a, view, now);
    if (s !== a) changed = true;
    if (s) next.push(s);
  }
  if (changed) publish(next);
}

function subscribe(cb: () => void): () => void {
  if (!hearing) {
    hearing = true;
    onAhead<Event>((e) => {
      if (e.from === me) return;
      if (e.put) put(e.put, false);
      if (e.drop) drop(e.drop, false);
    });
  }
  listeners.add(cb);
  return () => listeners.delete(cb);
}

const snapshot = () => all;

/** Every change shown ahead of the engine, this window's and the others'. */
export function useAhead(): Ahead[] {
  return useSyncExternalStore(subscribe, snapshot, snapshot);
}

/** The verdict on its way to GitHub for the PR `key`, from any window and whatever asked it (a
 *  PR's box or strip, its menu, PRs approved together): none once GitHub has answered. A second
 *  verdict waits until then. */
export function reviewOnItsWay(key: string): Verdict | null {
  const a = all.find((x) => x.change.kind === 'pr-review' && x.change.key === key && x.doneAt == null);
  return a?.change.kind === 'pr-review' ? a.change.verdict : null;
}

export function useReviewOnItsWay(key: string): Verdict | null {
  return useSyncExternalStore(subscribe, () => reviewOnItsWay(key));
}

/** What the window shows now, as the engine has it: its changes go as boards show them. */
export function observe(v: View): void {
  view = v;
  settle();
}

/** The steps of records this window's threads read messages of yours back as, the latest last: each
 *  is that message's for good, so none sent after it is taken for it. */
let claims: readonly { key: string; step: string; id: string; at: number }[] = [];
const CLAIMS_KEPT = 200;

/** The message a step of a session's record was read back as, by its id. */
export const sentAs = (key: string, step: string): string | undefined => claims.find((c) => c.step === step && c.key === key)?.id;
/** When the message a step of a session's record was read back as was sent on this window's clock. */
export const sentAt = (key: string, step: string): number | undefined => claims.find((c) => c.step === step && c.key === key)?.at;
/** Whether a step of a session's record is a message's that has gone from here since. */
export const claimedIn = (key: string) => (step: string) => sentAs(key, step) !== undefined;

/** A message the session's record has now, as its step `as`: its thread shows it from there. Null
 *  for one the record went on past without it. It's taken, not gone: it holds the session working
 *  until the board shows it so (`settled`), as the record can have the prompt before the board has
 *  the turn. Each window's thread takes it in for itself. Not one the board says its harness still
 *  holds (`queued`). */
export function delivered(id: string, as: string | null): void {
  const a = all.find((x) => x.id === id);
  if (!a || a.change.kind !== 'send' || a.queued || a.readAs !== undefined) return;
  const now = Date.now();
  if (as !== null) claims = [...claims, { key: a.change.key, step: as, id, at: a.at }].slice(-CLAIMS_KEPT);
  publish(all.map((x) => (x === a ? { ...recorded(a, now), readAs: as } : x)));
  // How long what you sent waited on each step of the way, for the perf log.
  const after = (at: number | null | undefined) => (at == null ? 'never' : `${at - a.at} ms`);
  perfMark(`sent${a.queuedAs != null ? ', held till its turn ended' : ''}: went in ${after(a.doneAt)}, taken by ${after(a.takenAt)}, ${as === null ? 'gone past without it' : 'read back'} by ${after(now)}`);
  settle(now);
}

/** A message the thread said it can't see reaching the session, put away. */
export function dismiss(id: string): void {
  drop(id, true);
}

function made(change: Change): Ahead {
  return { id: `${me}:${Date.now().toString(36)}:${++seq}`, change, at: Date.now(), doneAt: null, shownAt: null };
}

/** The engine answered: the change now waits for a board this new, or for one that shows it. */
function answered(id: string, shownAt: number | null, queuedAs?: string): void {
  const a = all.find((x) => x.id === id);
  if (a) put({ ...a, doneAt: Date.now(), shownAt, ...(queuedAs != null && { queuedAs }) }, true);
}

/** Takes todos out of what waits on you in every window at once, as `act` (the change that takes
 *  them out: done, snoozed, a session started on them) goes; they come back with why when it
 *  fails. `act` resolves with the time of the first board that shows it, or null where no board
 *  says (a start), when they're kept out a while for the board to catch up. */
export function todoLeftAhead(ids: string[], act: Promise<number | null>): Promise<void> {
  const a = made({ kind: 'todo-left', ids });
  put(a, true);
  return act.then(
    (shownAt) => answered(a.id, shownAt),
    (e: unknown) => {
      drop(a.id, true);
      throw e;
    },
  );
}

/** Takes back what took todos out of what waits on you ahead of the board (`todoLeftAhead`), as
 *  one snoozed is woken: the board says whether it waits, and no snooze made a moment before keeps
 *  it out. One taken out with others stays out. */
export function todoBackAhead(ids: string[]): void {
  for (const a of all) if (a.change.kind === 'todo-left' && a.change.ids.every((id) => ids.includes(id))) drop(a.id, true);
}

/** Marks sessions seen, in every window at once. Rejects with why when the engine can't. */
/** Marks sessions unread, showing it at once (`markUnread`). */
export function unreadAhead(keys: string[]): Promise<void> {
  if (keys.length === 0) return Promise.resolve();
  const a = made({ kind: 'unread', keys });
  put(a, true);
  return markUnread(keys).then(
    (shownAt) => answered(a.id, shownAt),
    (e: unknown) => {
      drop(a.id, true);
      throw e;
    },
  );
}

/** Marks sessions seen, showing it at once: by `mark`, where something else marks them (a side
 *  conversation asked with `seen`), else `markSeen`. */
export function seenAhead(keys: string[], mark: (keys: string[]) => Promise<number | null> = markSeen): Promise<void> {
  if (keys.length === 0) return Promise.resolve();
  const a = made({ kind: 'seen', keys });
  put(a, true);
  return mark(keys).then(
    (shownAt) => answered(a.id, shownAt),
    (e: unknown) => {
      drop(a.id, true);
      throw e;
    },
  );
}

/** Sets sessions that need you aside until their side conversations answer, in every window at
 *  once (`asideSessions`). */
export function asideAhead(keys: string[]): Promise<void> {
  if (keys.length === 0) return Promise.resolve();
  const a = made({ kind: 'aside', keys });
  put(a, true);
  return asideSessions(keys).then(
    (shownAt) => answered(a.id, shownAt),
    (e: unknown) => {
      drop(a.id, true);
      throw e;
    },
  );
}

/** Snoozes sessions until `until`, or wakes them now with null, in every window at once; with
 *  `room`, until their accounts have room, `until` at the latest. */
export function snoozeAhead(keys: string[], until: number | null, picked = false, room = false, wake?: SnoozeWake): Promise<void> {
  if (keys.length === 0) return Promise.resolve();
  const wakeOn = wake ?? (room ? 'room' : undefined);
  const forRoom = room || wakeOn === 'room';
  const a = made({ kind: 'snooze', keys, until, ...(picked && { picked }), ...(forRoom && { room: true }), ...(wakeOn && { wake: wakeOn }) });
  put(a, true);
  return snoozeSessions(keys, until, forRoom, wakeOn).then(
    (shownAt) => answered(a.id, shownAt),
    (e: unknown) => {
      drop(a.id, true);
      throw e;
    },
  );
}

/** Quiets sessions, or makes them heard again with false, in every window at once. */
export function quietAhead(keys: string[], quiet: boolean): Promise<void> {
  if (keys.length === 0) return Promise.resolve();
  const a = made({ kind: 'quiet', keys, quiet });
  put(a, true);
  return quietSessions(keys, quiet).then(
    (shownAt) => answered(a.id, shownAt),
    (e: unknown) => {
      drop(a.id, true);
      throw e;
    },
  );
}

/** Puts labels on sessions and takes others off, by name, in every window at once: `add` as each
 *  will show, a new one in the color its device will give it (todos.ts `nextColor`). Rejects with
 *  why when a device didn't. */
export function labelAhead(keys: string[], add: Label[], remove: string[]): Promise<void> {
  if (keys.length === 0 || (add.length === 0 && remove.length === 0)) return Promise.resolve();
  const a = made({ kind: 'label', keys, add, remove });
  put(a, true);
  return labelSessions(
    keys,
    add.map((l) => l.name),
    remove,
  ).then(
    (shownAt) => answered(a.id, shownAt),
    (e: unknown) => {
      drop(a.id, true);
      throw e;
    },
  );
}

/** Moves sessions to the top of what waits on you, or back to their places with false, in every
 *  window at once. */
export function raiseAhead(keys: string[], raised: boolean): Promise<void> {
  if (keys.length === 0) return Promise.resolve();
  const a = made({ kind: 'raise', keys, raised });
  put(a, true);
  return raiseSessions(keys, raised).then(
    (shownAt) => answered(a.id, shownAt),
    (e: unknown) => {
      drop(a.id, true);
      throw e;
    },
  );
}

/** Says sessions' work is urgent, or clears it with false, in every window at once: each goes ahead
 *  of the rest every time it waits on you, until its work is finished. */
export function urgentAhead(keys: string[], urgent: boolean): Promise<void> {
  if (keys.length === 0) return Promise.resolve();
  const a = made({ kind: 'urgent', keys, urgent });
  put(a, true);
  return urgentSessions(keys, urgent).then(
    (shownAt) => answered(a.id, shownAt),
    (e: unknown) => {
      drop(a.id, true);
      throw e;
    },
  );
}

/** Makes sessions Loud, or takes that off with false, in every window at once: each goes ahead of
 *  the rest every time it waits on you, until you say otherwise. */
export function loudAhead(keys: string[], loud: boolean): Promise<void> {
  if (keys.length === 0) return Promise.resolve();
  const a = made({ kind: 'loud', keys, loud });
  put(a, true);
  return loudSessions(keys, loud).then(
    (shownAt) => answered(a.id, shownAt),
    (e: unknown) => {
      drop(a.id, true);
      throw e;
    },
  );
}

/** How long a window waits on the main window's Pick a time… (snooze.ts `timesMenu`): one left
 *  open longer, or cancelled, says nothing in the window it was asked from. */
const PICK_MS = 10 * 60_000;

/** The Pick a time… this window waits on (`snoozedFrom`), to stop waiting: one at a time. */
let picking: (() => void) | null = null;

/** Calls `heard` once Pick a time…'s dialog (ui/SnoozeDialog.tsx), in the main window, snoozes
 *  these sessions or your review of these PRs, so the window it was asked from says they left, as
 *  it does for a time in its own menu. It's called as the snooze is put, before the window draws
 *  it, as a time of the menu's own settles: once drawn, the session is no longer in the waiting
 *  list a queue goes on from (queue.ts `left`). Never, when the dialog is put away, left open past
 *  `wait`, or asked again from this window: a snooze of the window's own isn't it, nor one asked
 *  for since. */
export function snoozedFrom(keys: string[], reviews: boolean, heard: () => void, wait = PICK_MS): void {
  picking?.();
  const since = Date.now();
  const same = (a: Ahead) => {
    const c = a.change;
    return a.at >= since && (c.kind === 'snooze' || c.kind === 'review-snooze') && !!c.picked && (c.kind === 'review-snooze') === reviews && c.until != null && c.keys.length === keys.length && c.keys.every((k) => keys.includes(k));
  };
  const unsubscribe = subscribe(() => {
    if (!all.some(same)) return;
    stop();
    heard();
  });
  const timer = setTimeout(() => stop(), wait);
  const stop = () => {
    clearTimeout(timer);
    unsubscribe();
    if (picking === stop) picking = null;
  };
  picking = stop;
}

/** Snoozes your review of PRs (by PR key) until `until`, or wakes them now with null, in every
 *  window at once. */
export function snoozeReviewsAhead(keys: string[], until: number | null, picked = false, wake?: SnoozeWake): Promise<void> {
  if (keys.length === 0) return Promise.resolve();
  const a = made({ kind: 'review-snooze', keys, until, ...(picked && { picked }), ...(wake && { wake }) });
  put(a, true);
  return snoozeReviews(keys, until, wake).then(
    (shownAt) => answered(a.id, shownAt),
    (e: unknown) => {
      drop(a.id, true);
      throw e;
    },
  );
}

/** Does what a PR's merge box asked (MergeBox.tsx). A merge shows in every window as it's asked,
 *  the PR merged and out of what waits on your review, and goes back with why when GitHub refuses
 *  it; what else the box does waits on GitHub. Resolves with what GitHub couldn't do after (a
 *  branch that stayed). */
export function mergeAhead(pr: Pick<PrItem, 'key' | 'repoSlug' | 'number'>, id: string, op: MergeOp): Promise<string | null> {
  if (op.op !== 'merge') return mergePr(pr.repoSlug, pr.number, id, op).then((d) => d.note);
  return merging(pr, id, op).then((d) => d.note);
}

/** Merge and done… (ui/MergeDone.tsx): merges a PR as `mergeAhead` does, and once it's merged
 *  the engine marks the session `key` done, ending work under way too, so that's done even when
 *  the window that asked has gone by then. The session shows seen and archived as it's asked, as
 *  Mark as done does (`doneAhead`), and is back as it was where GitHub refuses the merge or the
 *  engine didn't mark it done. */
export function mergeDoneAhead(pr: Pick<PrItem, 'key' | 'repoSlug' | 'number'>, id: string, op: MergeOp & { op: 'merge' }, key: string, helpers: HelpersChosen = { end: [], keep: [] }): Promise<MergeDone> {
  const shown = doneShown(key);
  return merging(pr, id, op, key, helpers).then(
    (d) => {
      shown.answered(d.done);
      return d;
    },
    (e: unknown) => {
      shown.back();
      throw e;
    },
  );
}

/** A merge, shown merged in every window as it's asked, and back with why when GitHub refuses it. */
function merging(pr: Pick<PrItem, 'key' | 'repoSlug' | 'number'>, id: string, op: MergeOp, done?: string, helpers: HelpersChosen = { end: [], keep: [] }): Promise<MergeDone> {
  const a = made({ kind: 'pr-merge', key: pr.key });
  put(a, true);
  return mergePr(pr.repoSlug, pr.number, id, op, done, helpers).then(
    (d) => {
      answered(a.id, d.shownAt);
      return d;
    },
    (e: unknown) => {
      drop(a.id, true);
      throw e;
    },
  );
}

/** Reviews a PR as you (`reviewPr`): it's out of what waits on your review in every window as
 *  it's asked, showing your review (of `commit`, a draft's, where that isn't the commit the PR's
 *  at), and back, with why, if GitHub refuses it. The engine does the same as GitHub has it
 *  (ghpoll.rs `on_approved`) and shows that before it answers, so the change goes a while after.
 *  With `after`, GitHub is asked once that settles: several approved together all show at once,
 *  and are on their way (`reviewOnItsWay`) until each is answered. One asked while another of the
 *  same PR is on its way, from wherever, rejects with why rather than give a second review. */
export function reviewAhead(pr: Pick<PrItem, 'key' | 'repoSlug' | 'number'>, verdict: Verdict, body: string, agents = false, commit: string | null = null, after?: Promise<unknown>): Promise<Reviewed> {
  if (reviewOnItsWay(pr.key)) return Promise.reject(new Error(`A review of #${pr.number} is on its way to GitHub already`));
  const a = made({ kind: 'pr-review', key: pr.key, verdict, commit });
  put(a, true);
  const ask = () => {
    // One that waited its turn is on its way from now: what lapses one GitHub never answered
    // counts from here.
    if (after) put({ ...a, at: Date.now() }, true);
    return reviewPr(pr.repoSlug, pr.number, verdict, body, agents);
  };
  return (after ? after.then(ask, ask) : ask()).then(
    (done) => {
      answered(a.id, null);
      return done;
    },
    (e: unknown) => {
      drop(a.id, true);
      throw e;
    },
  );
}

/** Archives or unarchives a session, in every window at once. Rejects with why when it can't:
 *  Codex didn't archive the thread, say. */
export function archiveAhead(key: string, archived: boolean): Promise<void> {
  const a = made({ kind: 'archive', key, archived });
  put(a, true);
  return archiveSession(key, archived).then(
    (shownAt) => answered(a.id, shownAt),
    (e: unknown) => {
      drop(a.id, true);
      throw e;
    },
  );
}

/** Done with a session: marked seen and archived in every window at once, as the engine ends
 *  it (actions.rs `done`). One the engine held for work under way comes back, and so does one it
 *  couldn't do, which rejects with why. With `after`, the engine is asked once that settles:
 *  several done together all show at once, and their terminals close one after another.
 *  Its helpers go as `helpers` chose. With `cleanUp` it's Archive: the worktree made for it goes
 *  now, rather than in a few days. */
export function doneAhead(key: string, stop: boolean, after?: Promise<unknown>, helpers: HelpersChosen = { end: [], keep: [] }, cleanUp = false): Promise<Done> {
  const shown = doneShown(key);
  const ask = () => sessionDone(key, stop, helpers, cleanUp);
  const asked = after ? after.then(ask, ask) : ask();
  return asked.then(
    (r) => {
      shown.answered(r);
      return r;
    },
    (e: unknown) => {
      shown.back();
      throw e;
    },
  );
}

/** The session `key` shown done, seen and archived, in every window as it's asked: kept once the
 *  engine says it's done (`answered`) until a board shows it, back as it was where it isn't. */
function doneShown(key: string): { answered: (r: Done | undefined) => void; back: () => void } {
  const seen = made({ kind: 'seen', keys: [key] });
  const archived = made({ kind: 'archive', key, archived: true });
  put(seen, true);
  put(archived, true);
  const back = () => {
    drop(seen.id, true);
    drop(archived.id, true);
  };
  return {
    answered: (r) => {
      if (!r?.done) return back();
      answered(seen.id, r.at ?? null);
      answered(archived.id, r.at ?? null);
    },
    back,
  };
}

/** Names a session where its harness keeps its name, in every window at once, and a bot with its
 *  session, whose name is the bot's (the engine's actions/session.rs `rename`; on another of your
 *  machines, through the bot's settings there). Rejects with why when it can't: OpenCode's service
 *  isn't running, or another bot has the name, say. */
export function renameAhead(s: Pick<Session, 'key' | 'bot'>, name: string): Promise<void> {
  const { key, bot } = s;
  const a = made({ kind: 'rename', key, title: nameShown(name) });
  put(a, true);
  const there = bot?.current && bot.id.startsWith('@') ? botSettings(bot.id).then((b) => botSettings(bot.id, { ...b, name })) : Promise.resolve(null);
  // Named there, the bot has its name, whether its session's harness can keep one now or not.
  return there.then((named) => (named ? renameSession(key, name).catch(() => null) : renameSession(key, name))).then(
    (shownAt) => answered(a.id, shownAt),
    (e: unknown) => {
      drop(a.id, true);
      throw e;
    },
  );
}

/** Answers the call `id` a session waits on (`sessionAnswer`). An answer that lets it go on shows
 *  it working in every window at once; a plain deny waits for the board, as does allowing a
 *  schedule's commands, which starts no turn of it. What you said with it, the
 *  words of a No or your answers to its questions (`asked`, where its record keeps them), shows in
 *  its thread at once too, until its record has it. Resolves with what happened; rejects with why
 *  it didn't go, the session showing as it was. */
export function answerAhead(s: Session, id: string, answer: 'allow' | 'deny' | 'always', answers?: Answers, message?: string, asked?: Question[]): Promise<AnswerResult> {
  const words = message?.trim();
  const goesOn = answer !== 'deny' || !!words;
  const shown: Ahead[] = [];
  if (goesOn && s.status === 'needs' && !s.asks && !onlyScheduleAsks(s)) shown.push(made({ kind: 'answer', key: s.key, since: s.statusSince ?? null }));
  const given = answers && asked?.length ? { answers, questions: asked } : words ? 'words' : null;
  if (given) shown.push(made({ kind: 'send', key: s.key, text: words ?? '', working: true, starts: false, given }));
  for (const a of shown) put(a, true);
  return sessionAnswer(s.key, id, answer, answers, message).then(
    (said) => {
      for (const a of shown) answered(a.id, null);
      return said;
    },
    (e: unknown) => {
      for (const a of shown) drop(a.id, true);
      throw e;
    },
  );
}

/** Answers an open question (`pendingId`, bound to `pendingInstance` when present) using a message
 *  held in Codealong's outbox (`heldId`), showing the session working at once across windows as
 *  `answerAhead` does. */
export function answerHeldAhead(s: Session, pendingId: string, heldId: string, pendingInstance?: number | null): Promise<string> {
  if (s.status !== 'needs' || s.asks) return sessionUseHeld(s.key, pendingId, heldId, pendingInstance);
  const a = made({ kind: 'answer', key: s.key, since: s.statusSince ?? null });
  put(a, true);
  return sessionUseHeld(s.key, pendingId, heldId, pendingInstance).then(
    (said) => {
      answered(a.id, null);
      return said;
    },
    (e: unknown) => {
      drop(a.id, true);
      throw e;
    },
  );
}

/** Turns on Codealong's auto-acceptance of tool-call permission prompts for hosted session `s`
 *  and allows what it currently waits on, showing the session working at once across windows as
 *  `answerAhead` does. */
export function acceptAllAhead(s: Session): Promise<string> {
  if (s.status !== 'needs' || s.asks) return setSessionAcceptAll(s.key, true);
  const a = made({ kind: 'answer', key: s.key, since: s.statusSince ?? null });
  put(a, true);
  return setSessionAcceptAll(s.key, true).then(
    (said) => {
      answered(a.id, null);
      return said;
    },
    (e: unknown) => {
      drop(a.id, true);
      throw e;
    },
  );
}

/** Messages in this window not yet gone, by session, in the order they were sent. */
const queued = new Map<string, { id: string; text: string; toDraft: boolean; failed: unknown }[]>();
/** Each session's last message on its way: the next one waits for it. */
const tails = new Map<string, Promise<unknown>>();

/** Whether how a send went is worth saying where a sent message usually goes without a word: it
 *  was put on the clipboard or in its app rather than sent, it went as a message from Codealong
 *  because its terminal couldn't be typed into, it may not have gone in, or it went to the
 *  session's bot instead. */
export function sentWorthSaying(sent: Sent): boolean {
  return sent.opened || !!sent.fellBack || !!sent.uncertain || !!sent.toBot;
}

/**
 * Sends a message to a session, shown at once. Resolves with what happened once it went. When it
 * doesn't go, it and every message sent after it are back in the session's draft, before
 * whatever's been written since, and each rejects with why. `toDraft: false` leaves the draft
 * alone, for a caller that puts the text back itself (the quick panel's input). `now` sends it
 * into the turn the session is taking at once (Send now). `resume`: a session that isn't running
 * goes on there with it (start.rs `resume`), rather than in a terminal. `starts: false` is for one
 * that may start no turn (a command for its shell), which the session isn't shown working for
 * meanwhile.
 */
function sendQueued(s: Session, text: string, toDraft: boolean, working: boolean, starts: boolean, dispatch: () => Promise<Sent>): Promise<Sent> {
  const key = s.key;
  const afterAt = Math.max(s.lastActivity, s.lastPromptAt) || undefined;
  const a = made({ kind: 'send', key, text, working, starts, ...(afterAt != null && { afterAt }) });
  put(a, true);
  const mine = { id: a.id, text, toDraft, failed: undefined as unknown };
  queued.set(key, [...(queued.get(key) ?? []), mine]);
  const leave = () => {
    const left = (queued.get(key) ?? []).filter((q) => q !== mine);
    if (left.length > 0) queued.set(key, left);
    else queued.delete(key);
  };
  const before = tails.get(key) ?? Promise.resolve();
  const flight = before
    // Only waits for the one before, which says how it went itself.
    .catch(() => {})
    .then(() => {
      // One before it didn't go, so this one didn't either: it's in the box already.
      if (mine.failed !== undefined) throw mine.failed;
      return dispatch();
    });
  tails.set(key, flight);
  const clear = () => {
    if (tails.get(key) === flight) tails.delete(key);
  };
  return flight.then(
    (sent) => {
      leave();
      clear();
      // Opened with it to paste rather than sent, or gone to the session's bot, which takes it in
      // the session it keeps going: nothing to wait for in this one.
      if (sent.opened || sent.toBot) drop(a.id, true);
      else answered(a.id, null, sent.queued ?? undefined);
      return sent;
    },
    (e: unknown) => {
      if (mine.failed === undefined) {
        // It and the messages after it, which wait on it, go back in the box in order.
        const list = queued.get(key) ?? [];
        const later = list.slice(list.indexOf(mine) + 1);
        for (const q of later) q.failed = e;
        const texts = [mine, ...later].filter((q) => q.toDraft).map((q) => q.text);
        if (texts.length > 0) restoreDraft(key, [...texts, readDraft(key)].filter((t) => t.trim()).join('\n\n'));
        for (const q of [mine, ...later]) drop(q.id, true);
      }
      leave();
      clear();
      throw e;
    },
  );
}

export function sendAhead(s: Session, text: string, { toDraft = true, now = false, doneAfter = false, resume, starts = startsTurn(s) }: { toDraft?: boolean; now?: boolean; doneAfter?: boolean; resume?: ResumeIn; starts?: boolean } = {}): Promise<Sent> {
  const working = s.status === 'working' || stuckMidTurn(s) || waitsOnYou(s);
  return sendQueued(s, text, toDraft, working, starts, () =>
    resume
      ? doneAfter
        ? resumeSession(s.key, resume, text, true)
        : resumeSession(s.key, resume, text)
      : doneAfter
        ? sendToSession(s.key, text, now, true)
        : sendToSession(s.key, text, now),
  );
}

/** Sends a user message to a bot (`deliverToBot`), letting the engine choose live session
 *  delivery vs `Op::Send` at send time. When the bot currently has a live session that isn't
 *  waiting on a prompt, shows the message optimistically on that session until it delivers or
 *  falls back to `Op::Send` (`sent.toBot`). */
export function sendBotAhead(botId: string, session: Session | null, text: string, { toDraft = true, now = false }: { toDraft?: boolean; now?: boolean } = {}): Promise<Sent> {
  if (!session || !session.live || waitsOnYou(session)) {
    return deliverToBot(botId, text, now);
  }
  return sendQueued(session, text, toDraft, session.status === 'working' || stuckMidTurn(session), startsTurn(session), () => deliverToBot(botId, text, now));
}

/** Sends a prompt to a session target from the quick panel: a bot's current session routes
 *  through `sendBotAhead` (picking live send vs `Op::Send` at send time), and every other session
 *  through `sendAhead`. */
export function sendTargetAhead(session: Session, text: string, { toDraft = true, now = false }: { toDraft?: boolean; now?: boolean } = {}): Promise<Sent> {
  return session.bot?.current ? sendBotAhead(session.bot.id, session, text, { toDraft, now }) : sendAhead(session, text, { toDraft, now });
}

/** The prompt a new session was started with at `at`, shown in its thread from when that opens until
 *  its record has it: the panel it was written in goes as the board lists the session, which can be
 *  before there's a record to read. None where the harness hasn't named the session yet. */
export function startedAhead(key: string | null | undefined, prompt: string, at: number): void {
  if (!key || !prompt.trim()) return;
  put({ ...made({ kind: 'send', key, text: prompt, working: false, starts: true }), at, doneAt: Date.now() }, true);
}

/**
 * Sends a message the session's harness holds until its turn ends into the turn it's taking now
 * (`sessionSteer`), shown at once in its place: sending, then sent until the session's record
 * has it, which out of the queue is only at the turn's next step. Resolves with what happened;
 * when it doesn't go it's still held, and rejects with why.
 */
export function steerAhead(s: Session, m: QueuedMessage): Promise<string> {
  const shown = steering(s, m);
  return sessionSteer(s.key, m.id).then(
    (said) => {
      shown.went();
      return said;
    },
    (e: unknown) => {
      shown.back();
      throw e;
    },
  );
}

/**
 * Sends all of `held`, in the order they wait, into the turn the session's taking now, each shown
 * at once as `steerAhead` shows one. Each is asked for once the one before it has gone, so they
 * go in in order; where asking for one sends all its harness holds (`sendsAllHeld`), only the
 * first is. When one doesn't go, it and those after it are still held, and it rejects with why.
 */
export async function steerAllAhead(s: Session, held: readonly QueuedMessage[]): Promise<void> {
  const left = held.map((m) => ({ id: m.id, ...steering(s, m) }));
  const atOnce = sendsAllHeld(s.hosted ? null : s.harness);
  try {
    while (left.length > 0) {
      await sessionSteer(s.key, left[0].id);
      for (const m of left.splice(0, atOnce ? left.length : 1)) m.went();
    }
  } catch (e) {
    for (const m of left) m.back();
    throw e;
  }
}

/** Shows `m` as sent into the turn, until its record has it (`went`) or it's held again (`back`). */
function steering(s: Session, m: QueuedMessage): { went: () => void; back: () => void } {
  // One of yours it holds is still its send's, which the thread hides behind the queue's row (by
  // `queuedAs`): this takes its place, its words as you wrote them, and gives it back if it
  // doesn't go.
  const was = all.find((x) => x.change.kind === 'send' && x.change.key === s.key && x.queuedAs === m.id);
  const text = was && was.change.kind === 'send' ? was.change.text : m.text;
  const afterAt = Math.max(s.lastActivity, s.lastPromptAt) || undefined;
  const a = made({ kind: 'send', key: s.key, text, working: true, starts: false, steers: m.id, ...(m.said != null && { held: m }), ...(afterAt != null && { afterAt }) });
  if (was) drop(was.id, true);
  put(a, true);
  return {
    went: () => answered(a.id, null),
    back: () => {
      drop(a.id, true);
      if (was) put(was, true);
    },
  };
}

/**
 * Takes a message the session's harness holds until its turn ends out of what it holds
 * (`sessionUnqueue`), so it never goes: its thread stops showing it at once, and one of yours
 * with it, and shows them again if it's still held after all. Where the harness gave back the
 * others it held with it, which went back in under new ids, one of yours among them goes on
 * showing as held. Resolves with what happened; rejects with why it wasn't taken out.
 */
export function unqueueAhead(s: Session, m: QueuedMessage): Promise<string> {
  const yours = (id: string) => all.find((x) => x.change.kind === 'send' && x.change.key === s.key && x.queuedAs === id);
  const was = yours(m.id);
  const a = made({ kind: 'unqueue', key: s.key, id: m.id });
  if (was) drop(was.id, true);
  put(a, true);
  return sessionUnqueue(s.key, m.id).then(
    (done) => {
      answered(a.id, null);
      for (const r of done.requeued ?? []) {
        const sent = yours(r.was);
        if (sent) put({ ...sent, queuedAs: r.now }, true);
      }
      return done.message;
    },
    (e: unknown) => {
      drop(a.id, true);
      if (was) put(was, true);
      throw e;
    },
  );
}
