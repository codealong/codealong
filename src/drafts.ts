// What you wrote to a session and haven't sent, kept per session in local storage, which every
// window of Codealong shares: the floating bar's peek, the waiting window and a
// session's panel show the same draft. It outlasts the peek closing or moving to another session,
// the session changing its place on the bar, and a restart. Sending it clears it.

import { browserStorage } from './stored';

/** Each session's draft is its own item, so windows writing drafts for different sessions never
 *  write over each other's. */
const PREFIX = 'codealong.draft.';
/** The last prompt put back in a session's box, so each goes back once: a box you cleared of it
 *  stays clear. */
const PUT_BACK = 'codealong.putback.';
/** Returned queued message ids already restored to a session's box (`returnQueued`), so each is
 *  restored once across windows and reloads. */
const RETURNED = 'codealong.returned.';
const RETURNED_CAP = 50;
/** Tells this window's boxes that a prompt was put back; other windows hear `storage`. */
const HERE = 'codealong-draft';
/** A draft nobody has touched for this long is dropped: its session has most likely ended. */
const KEEP_MS = 30 * 24 * 60 * 60 * 1000;

/** The part of `Storage` drafts use, so tests can hand in their own. */
export type DraftStorage = Pick<Storage, 'getItem' | 'setItem' | 'removeItem' | 'key' | 'length'>;

/** Minimal Web Locks surface used to serialize cross-window draft merges (`navigator.locks`). */
export interface DraftLockManager {
  request<T>(name: string, callback: () => T | Promise<T>): Promise<T>;
}

interface Stored {
  text: string;
  /** When it was last written, in ms. */
  at: number;
  /** Returned queued prompt ids already merged into this draft (`returnQueued`), stored in the
   *  same item as `text` so restored text and its receipt commit atomically. */
  returned?: string[];
}

/** Drafts for a window whose storage can't be used: they last as long as the window. */
const unstored = new Map<string, string>();
const unstoredReturned = new Map<string, Set<string>>();
const localLockTails = new Map<string, Promise<unknown>>();
let pruned = false;

function defaultLocks(): DraftLockManager | null {
  if (typeof navigator === 'undefined') return null;
  const locks = (navigator as Navigator & { locks?: DraftLockManager }).locks;
  return locks && typeof locks.request === 'function' ? locks : null;
}

function withLocalLock<T>(name: string, fn: () => T | Promise<T>): Promise<T> {
  const prev = localLockTails.get(name) ?? Promise.resolve();
  const next = prev.then(fn, fn);
  const settled = next.then(() => undefined, () => undefined);
  localLockTails.set(name, settled);
  void settled.then(() => {
    if (localLockTails.get(name) === settled) localLockTails.delete(name);
  });
  return next;
}

function storage(): DraftStorage | null {
  return browserStorage();
}

function parse(raw: string | null): Stored | null {
  if (raw == null) return null;
  try {
    const v: unknown = JSON.parse(raw);
    if (typeof v === 'object' && v !== null && typeof (v as Stored).text === 'string') {
      const at = (v as Stored).at;
      const ret = (v as Stored).returned;
      const returned = Array.isArray(ret) ? ret.filter((id): id is string => typeof id === 'string') : undefined;
      return { text: (v as Stored).text, at: typeof at === 'number' ? at : 0, ...(returned?.length ? { returned } : {}) };
    }
  } catch {
    // Not one of ours.
  }
  return null;
}

/** The draft for a session, or ''. One this window couldn't store is newer than any stored. */
export function readDraft(key: string, store: DraftStorage | null = storage()): string {
  const kept = unstored.get(key);
  if (kept !== undefined || !store) return kept ?? '';
  try {
    return parse(store.getItem(PREFIX + key))?.text ?? '';
  } catch {
    return '';
  }
}

/** Keeps what's written to a session; an empty text drops its draft unless it carries returned-id
 *  receipts (from storage or the in-memory fallback) that must stay until pruned or superseded. */
export function writeDraft(key: string, text: string, store: DraftStorage | null = storage(), now = Date.now()): void {
  if (store) {
    if (!pruned) {
      pruned = true;
      pruneDrafts(store, now);
    }
    try {
      const mergedReturned: string[] = [];
      const pushUnique = (list: Iterable<string> | undefined) => {
        if (!list) return;
        for (const id of list) if (!mergedReturned.includes(id)) mergedReturned.push(id);
      };
      pushUnique(parse(store.getItem(PREFIX + key))?.returned);
      pushUnique(unstoredReturned.get(key));
      if (text || mergedReturned.length) {
        const stored: Stored = { text, at: now, ...(mergedReturned.length ? { returned: mergedReturned } : {}) };
        store.setItem(PREFIX + key, JSON.stringify(stored));
      } else {
        store.removeItem(PREFIX + key);
      }
      unstored.delete(key);
      unstoredReturned.delete(key);
      return;
    } catch {
      // Storage is full or unavailable: this window keeps it at least.
    }
  }
  if (text) unstored.set(key, text);
  else if (store) unstored.set(key, '');
  else unstored.delete(key);
}

/** Where what's written to a session's side conversation (side.ts) is kept: a draft apart from
 *  the session's own, so what was typed for the copy is never sent to the session, from this
 *  window or another, and the session's draft is there again once the side conversation is put
 *  away. */
export function sideDraft(key: string): string {
  return `side:${key}`;
}

/** Where your answers to the questions a session asks you are kept until they go
 *  (`AnswersDraft`): a draft of their own, never the box's. */
export function answersDraft(key: string): string {
  return `answers:${key}`;
}

/** Your picks and words so far for the questions of one call a session waits on (SessionReply.tsx
 *  `Questions`), written as JSON to its `answersDraft`. They're there again as you go to another
 *  session and back, in every window, and after a restart, until the call is answered. */
export interface AnswersDraft {
  /** The call they're for (`Pending.id`), which stays the same while it waits, through a restart
   *  of the server too (claude/asks.rs `request_id`): another call's questions start afresh,
   *  though they ask the same. */
  call: string;
  /** Your picks by question; one you haven't touched isn't in it, so a suggested pick still shows.
   *  They were picked among the call's questions as they were asked then, which can change as it
   *  waits, so the box takes only the ones still offered (QuestionList.tsx `stillOffered`). */
  picks: Record<string, string[]>;
  /** Your own words by question. */
  own: Record<string, string>;
  /** The question showing, by its place among them. */
  at: number;
  /** Session keys unchecked on an archive ask (`BotArchiveChoice`), kept across folds and windows. */
  unchecked?: string[];
}

/** The answers kept for `call`'s questions, from its draft's text; null for another call's or
 *  none. */
export function readAnswers(text: string, call: string): AnswersDraft | null {
  if (!text) return null;
  try {
    const v: unknown = JSON.parse(text);
    if (typeof v !== 'object' || v === null) return null;
    const d = v as Partial<AnswersDraft>;
    if (d.call !== call) return null;
    const picks: Record<string, string[]> = {};
    for (const [q, labels] of Object.entries(d.picks ?? {})) if (Array.isArray(labels)) picks[q] = labels.filter((l): l is string => typeof l === 'string');
    const own: Record<string, string> = {};
    for (const [q, words] of Object.entries(d.own ?? {})) if (typeof words === 'string') own[q] = words;
    const unchecked = Array.isArray(d.unchecked) ? [...new Set(d.unchecked.filter((k): k is string => typeof k === 'string' && k.length > 0))] : [];
    return { call, picks, own, at: typeof d.at === 'number' && d.at >= 0 ? Math.floor(d.at) : 0, ...(unchecked.length ? { unchecked } : {}) };
  } catch {
    return null;
  }
}

/** The text a call's answers are kept as: none while nothing's picked, written or gone on to. */
export function writtenAnswers(d: AnswersDraft): string {
  const unchecked = d.unchecked?.length ? [...new Set(d.unchecked.filter(Boolean))] : [];
  const empty = Object.keys(d.picks).length === 0 && Object.values(d.own).every((w) => !w) && d.at === 0 && unchecked.length === 0;
  if (empty) return '';
  return JSON.stringify(unchecked.length ? { call: d.call, picks: d.picks, own: d.own, at: d.at, unchecked } : { call: d.call, picks: d.picks, own: d.own, at: d.at });
}

/** Tells the windows' boxes what's written to a session now; the one in this window takes the
 *  cursor with `focus`. */
function tell(key: string, text: string, focus: boolean): void {
  if (typeof window !== 'undefined') window.dispatchEvent(new CustomEvent(HERE, { detail: { key, text, focus } }));
}

/** Adds `text` after what's written to a session, and to its box. For words that are nowhere else
 *  now (a held message taken back to edit), so unlike `putBack` it goes in whatever's written. */
export function addToDraft(key: string, text: string, focus = true, store: DraftStorage | null = storage(), now = Date.now()): void {
  const draft = readDraft(key, store);
  const next = draft.trim() ? `${draft.trimEnd()}\n\n${text}` : text;
  writeDraft(key, next, store, now);
  tell(key, next, focus);
}

/** Puts back what's written to a session, for words that went elsewhere and came back (a send
 *  that didn't go, ahead.ts `sendAhead`): every box shows it, this window's too, whatever sent it.
 *  The box doesn't take the cursor. */
export function restoreDraft(key: string, text: string, store: DraftStorage | null = storage(), now = Date.now()): void {
  writeDraft(key, text, store, now);
  tell(key, text, false);
}

/** Moves any unsent draft from `from` to `to` (when a bot's session rotates or transitions through
 *  its stand-in), prepending ahead of anything already written in `to` and notifying open boxes on
 *  both keys without moving the cursor. Returns true when something moved. */
export function moveDraft(from: string, to: string, store: DraftStorage | null = storage(), now = Date.now()): boolean {
  if (!from || !to || from === to) return false;
  const raw = readDraft(from, store);
  if (!raw.trim()) return false;
  const existing = readDraft(to, store);
  const merged = existing.trim() ? `${raw.trimEnd()}\n\n${existing}` : raw;
  writeDraft(to, merged, store, now);
  writeDraft(from, '', store, now);
  tell(from, '', false);
  tell(to, merged, false);
  return true;
}

/** `said` as it goes on after `before`: a space between, unless there's nothing before or it ends
 *  in white space already. Empty when nothing was said. */
export function saidAfter(before: string, said: string): string {
  const words = said.trim();
  if (!words) return '';
  return before === '' || /\s$/.test(before) ? words : ` ${words}`;
}

/** Adds what was said aloud (talk.ts) to what's written to a session, and to its box, which takes
 *  the cursor: on the same line, as typing on would be, where `addToDraft` starts a paragraph. */
export function addSpoken(key: string, said: string, store: DraftStorage | null = storage(), now = Date.now()): void {
  const draft = readDraft(key, store);
  const next = draft + saidAfter(draft, said);
  if (next === draft) return;
  writeDraft(key, next, store, now);
  tell(key, next, true);
}

/** A prompt the session took back before its agent saw it, put back in its box as Claude Code
 *  puts it back in its own (claude/conversation.rs): once for each prompt (`id` names it), and only when the
 *  box is empty, unless you asked for it (`asked`), which adds it after what's there. Says
 *  whether it put it there. */
export function putBack(key: string, id: string, text: string, asked = false, store: DraftStorage | null = storage(), now = Date.now()): boolean {
  if (!asked && store) {
    try {
      if (parse(store.getItem(PUT_BACK + key))?.text === id) return false;
      store.setItem(PUT_BACK + key, JSON.stringify({ text: id, at: now } satisfies Stored));
    } catch {
      // Without storage it may come back once more, in another window.
    }
  }
  const draft = readDraft(key, store);
  if (draft.includes(text)) {
    // Asked for when it's there already, the box takes the cursor.
    if (asked) tell(key, draft, true);
    return false;
  }
  if (draft.trim() && !asked) return false;
  addToDraft(key, text, asked, store, now);
  return true;
}

interface ReturnedRecord {
  ids: string[];
  at: number;
}

function readSnapshot(key: string, store: DraftStorage | null): { draft: string; seen: string[]; legacySeen: string[] } {
  const keptDraft = unstored.get(key);
  const keptReturned = unstoredReturned.get(key);
  let stored: Stored | null = null;
  if (store && (keptDraft === undefined || keptReturned === undefined)) {
    try {
      stored = parse(store.getItem(PREFIX + key));
    } catch {
      stored = null;
    }
  }
  const draft = keptDraft !== undefined ? keptDraft : (stored?.text ?? '');
  if (keptReturned !== undefined) return { draft, seen: [...keptReturned], legacySeen: [] };
  const ids: string[] = [];
  const pushUnique = (target: string[], list: readonly string[] | undefined) => {
    if (!list) return;
    for (const id of list) if (!target.includes(id)) target.push(id);
  };
  pushUnique(ids, stored?.returned);
  // Read legacy separate `codealong.returned.*` entries separately from atomic receipts: an
  // earlier build could reject the draft append under quota while accepting the smaller receipt,
  // leaving a pre-existing draft without the returned prompt. `returnQueued` only honors a legacy
  // receipt when the draft text actually contains that prompt.
  const legacyIds: string[] = [];
  if (store && stored && stored.text.trim()) {
    try {
      const raw = store.getItem(RETURNED + key);
      if (raw) {
        const v: unknown = JSON.parse(raw);
        if (typeof v === 'object' && v !== null && Array.isArray((v as ReturnedRecord).ids)) {
          pushUnique(legacyIds, (v as ReturnedRecord).ids.filter((id): id is string => typeof id === 'string'));
        }
      }
    } catch {
      // Not one of ours.
    }
  }
  return { draft, seen: ids, legacySeen: legacyIds };
}

/** Puts unsent queued prompts (`Session.returnedQueued`) back into the session's reply box once
 *  per message id, without stealing focus or clobbering anything already typed there. Reads text
 *  and receipts from a single snapshot and commits both in a single `setItem` so a partial storage
 *  failure or split read can neither acknowledge an unsaved draft nor duplicate a prompt.
 *  Returns the ids durably saved in storage so the caller can acknowledge them to the server. */
export function returnQueued(key: string, items: readonly { id: string; text: string }[], store: DraftStorage | null = storage(), now = Date.now()): string[] {
  if (items.length === 0) {
    if (unstoredReturned.has(key)) unstoredReturned.delete(key);
    return [];
  }
  const { draft, seen, legacySeen } = readSnapshot(key, store);
  const seenSet = new Set(seen);
  const legacySet = new Set(legacySeen);
  const fresh = items.filter((m) => {
    if (seenSet.has(m.id)) return false;
    const trimmed = m.text.trim();
    if (legacySet.has(m.id) && trimmed && draft.includes(trimmed)) return false;
    return true;
  });
  const active = new Set(items.map((m) => m.id));
  const retired = seen.filter((id) => !active.has(id)).slice(-RETURNED_CAP);
  const nextIds = [...retired, ...items.map((m) => m.id)];
  const toAdd = fresh.map((m) => m.text).filter((t) => t.trim());
  const nextText = toAdd.length > 0 ? (draft.trim() ? `${draft.trimEnd()}\n\n${toAdd.join('\n\n')}` : toAdd.join('\n\n')) : draft;

  if (store) {
    if (!pruned) {
      pruned = true;
      pruneDrafts(store, now);
    }
    try {
      const stored: Stored = { text: nextText, at: now, returned: nextIds };
      store.setItem(PREFIX + key, JSON.stringify(stored));
      unstored.delete(key);
      unstoredReturned.delete(key);
      try {
        store.removeItem(RETURNED + key);
      } catch {
        // Legacy key cleanup is best-effort.
      }
      if (nextText !== draft) tell(key, nextText, false);
      return items.map((m) => m.id);
    } catch {
      // Storage full or unavailable: keep both draft and receipt in memory and do not acknowledge.
    }
  }
  if (nextText !== draft || unstored.has(key)) unstored.set(key, nextText);
  unstoredReturned.set(key, new Set(nextIds));
  if (nextText !== draft) tell(key, nextText, false);
  return [];
}

/** Cross-window serialized `returnQueued`: acquires a per-session Web Lock (`navigator.locks`,
 *  falling back to an in-process queue on non-secure origins or test runtimes without Web Locks)
 *  so overlapping windows merging batches `[A]` and `[A, B]` never clobber each other's draft. */
export async function returnQueuedLocked(
  key: string,
  items: readonly { id: string; text: string }[],
  store: DraftStorage | null = storage(),
  now = Date.now(),
  locks: DraftLockManager | null = defaultLocks(),
): Promise<string[]> {
  const lockName = PREFIX + key;
  const run = () => returnQueued(key, items, store, now);
  if (locks) {
    try {
      return await locks.request(lockName, run);
    } catch {
      // Non-secure/opaque origin (e.g. file:// preview) rejects Web Locks: fall back locally.
    }
  }
  return withLocalLock(lockName, run);
}

/** Drops drafts, and notes of prompts put back, left alone for a month. */
export function pruneDrafts(store: DraftStorage, now = Date.now()): void {
  try {
    const stale: string[] = [];
    for (let i = 0; i < store.length; i++) {
      const k = store.key(i);
      if (!k?.startsWith(PREFIX) && !k?.startsWith(PUT_BACK) && !k?.startsWith(RETURNED)) continue;
      if (k.startsWith(RETURNED)) {
        let at = 0;
        try {
          const v = JSON.parse(store.getItem(k) ?? '') as Partial<ReturnedRecord>;
          at = typeof v.at === 'number' ? v.at : 0;
        } catch {
          at = 0;
        }
        if (now - at > KEEP_MS) stale.push(k);
        continue;
      }
      const v = parse(store.getItem(k));
      if (!v || now - v.at > KEEP_MS) stale.push(k);
    }
    for (const k of stale) store.removeItem(k);
  } catch {
    // Nothing to tidy when storage can't be read.
  }
}

/** The draft a storage event carries for a session: its new text, or null when the event is
 *  about something else. An event with no key means storage was cleared. */
export function draftChange(key: string, e: { key: string | null; newValue: string | null }): string | null {
  if (e.key === null) return '';
  if (e.key !== PREFIX + key) return null;
  return parse(e.newValue)?.text ?? '';
}

/** Calls `cb` with a session's draft when another window changes it (adds to it, or sends it),
 *  or a prompt is put back in it. `focus`: you asked for it here, so the box takes the cursor. */
export function onDraftChange(key: string, cb: (text: string, focus: boolean) => void): () => void {
  const listener = (e: StorageEvent) => {
    const text = draftChange(key, e);
    if (text !== null) cb(text, false);
  };
  const here = (e: Event) => {
    const d = (e as CustomEvent<{ key: string; text: string; focus: boolean }>).detail;
    if (d.key === key) cb(d.text, d.focus);
  };
  window.addEventListener('storage', listener);
  window.addEventListener(HERE, here);
  return () => {
    window.removeEventListener('storage', listener);
    window.removeEventListener(HERE, here);
  };
}
