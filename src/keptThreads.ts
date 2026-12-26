// The conversations this window showed last, so one you come back to is there at once, at its end,
// and only what's new comes in: opened each time from nothing, a session you switched to was blank
// until its record's first page was read, and then popped in whole. It's what was on screen, and
// the first page read since takes its place (`onto`), the same rows staying where they are.

import { useEffect } from 'react';
import type { BotShown } from './botConversation';
import { useLatest } from './latest';
import { isTeammateKey } from './teammates';
import type { Session, TranscriptItem, TranscriptPage } from './types';

/** A conversation as it was last shown. */
export interface KeptThread {
  items: TranscriptItem[];
  /** Where the page before `items` ends (`TranscriptPage.before`). */
  before: number | null;
  /** Whether `items` are all that was shown, rather than the end of a long one. */
  whole: boolean;
}

/** How many conversations are kept, how many steps of one are at most, and how many of a longer
 *  one's last are: more than a screen of them, however many fold into a line. */
const KEPT = 8;
const MOST = 600;
const END = 200;

const threads = new Map<string, KeptThread>();
/** Bots' conversations, by the bot's id, which are read as pages of their own (BotConversation.tsx). */
const bots = new Map<string, BotShown>();

/** Keeps `it` as the latest shown, letting go of the one shown longest ago. */
function keepIn<T>(kept: Map<string, T>, id: string, it: T): void {
  kept.delete(id);
  kept.set(id, it);
  for (const old of kept.keys()) {
    if (kept.size <= KEPT) break;
    kept.delete(old);
  }
}

/** Lets go of all of them, as a page that starts over does: for a test's, between its cases. */
export function forgetKept(): void {
  threads.clear();
  bots.clear();
}

export const keptBot = (id: string): BotShown | null => bots.get(id) ?? null;
export function keepBot(shown: BotShown): void {
  const past = shown.entries.length <= MOST ? 0 : shown.entries.length - END;
  keepIn(bots, shown.bot, past === 0 ? shown : { ...shown, start: shown.start + past, entries: shown.entries.slice(past) });
}

export const NOTHING_KEPT: KeptThread = { items: [], before: null, whole: false };

/** Which record a session's conversation is read from: one that goes on from another session's
 *  begins its own at its next prompt. */
export const threadId = (s: Pick<Session, 'key' | 'continues'>): string => `${s.key} ${s.continues ?? ''}`;

export const keptThread = (id: string): KeptThread => threads.get(id) ?? NOTHING_KEPT;

/** None of a teammate's, who can stop sharing it: it's read from them each time. */
export function keepThread(id: string, items: TranscriptItem[], before: number | null): void {
  if (items.length === 0 || isTeammateKey(id)) return;
  const whole = items.length <= MOST;
  keepIn(threads, id, whole ? { items, before, whole } : { items: items.slice(-END), before: items[items.length - END].cursor, whole });
}

/** The record's end as it's read now (`page`) with what was kept of the conversation from before
 *  it: the page alone where that doesn't reach it. */
export function onto(kept: KeptThread, page: TranscriptPage): Pick<TranscriptPage, 'items' | 'before'> {
  const first = page.items[0];
  const at = kept.whole && first ? kept.items.findIndex((it) => it.cursor === first.cursor) : -1;
  return at > 0 ? { items: [...kept.items.slice(0, at), ...page.items], before: kept.before } : page;
}

/** Keeps what a window shows of a conversation each time that changes, once it's `landed`: a read
 *  of the record `id` names, rather than what's still on screen of another. */
export function useKeepThread(id: string, landed: boolean, items: TranscriptItem[], before: number | null): void {
  const idNow = useLatest(id);
  useEffect(() => {
    if (landed) keepThread(idNow.current, items, before);
  }, [idNow, landed, items, before]);
}
