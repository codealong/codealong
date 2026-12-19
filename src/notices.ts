// What isn't working in the background, said in one place and one way: the board's notices
// (the engine's: a file that doesn't read, GitHub not answering) and any a window reports
// itself (`reportNotice`). `ui/Notices.tsx` draws them. What goes wrong with something you just
// did is a toast where you did it, never one of these.
import { useSyncExternalStore } from 'react';
import { emitNotice, onWindowNotice } from './api';
import { duration } from './format';
import { errorText } from './report';
import { BUSY_FRESH_NOTICE } from './serverWait';
import type { Notice } from './types';

/** What a dismissal goes by. A notice that comes back in other words is said again. */
export function noticeId(n: Notice): string {
  return `${n.key}\n${n.title}`;
}

/** The notices to show: those you haven't dismissed, one for each thing they're about. */
export function shownNotices(notices: Notice[], dismissed: string[]): Notice[] {
  const seen = new Set<string>();
  return notices.filter((n) => {
    const id = noticeId(n);
    if (seen.has(id) || dismissed.includes(id)) return false;
    seen.add(id);
    return true;
  });
}

/** The dismissals to keep: those whose notice still stands. One that went away is forgotten,
 *  so when it happens again it's said again. */
export function keptDismissals(dismissed: string[], notices: Notice[]): string[] {
  const standing = new Set(notices.map(noticeId));
  return dismissed.filter((id) => standing.has(id));
}

function clock(at: number): string {
  return new Date(at).toLocaleTimeString('en-US', { hour: 'numeric', minute: '2-digit' });
}

/** A notice in a few words: its title, and until when where that's known and still ahead. */
export function noticeLabel(n: Notice, now: number): string {
  return n.until && n.until > now ? `${n.title} until ${clock(n.until)}` : n.title;
}

/** When a notice ends, in full: `Until 3:43 PM, in 12m`. */
export function untilPhrase(n: Notice, now: number): string | null {
  return n.until && n.until > now ? `Until ${clock(n.until)}, in ${duration(now, n.until)}` : null;
}

/** What a notice offers: a file to open, a review that didn't start or wasn't posted to try
 *  again, an account to sign in, a busy server to replace, or the Mac's DNS cache to flush. */
export type NoticeAction = { label: string; opens: 'settings-file' } | { label: string; reviews: { key: string; number: number } } | { label: string; signsIn: string } | { label: string; startsFresh: true } | { label: string; flushesDns: true };

/** What a notice offers, by what it's about. */
export function noticeAction(n: Notice): NoticeAction | null {
  if (n.key === 'dns') return { label: 'Flush DNS…', flushesDns: true };
  if (n.key === 'config') return { label: 'Open config.toml', opens: 'settings-file' };
  // Its text says what this ends, so the card is the question the loading screen asks.
  if (n.key === BUSY_FRESH_NOTICE) return { label: 'End them and start fresh', startsFresh: true };
  if (n.reviewAgain) return { label: 'Try again', reviews: { key: n.reviewAgain, number: Number(n.reviewAgain.split('#')[1]) } };
  if (n.signIn) return { label: 'Sign in', signsIn: n.signIn };
  return null;
}

// ---- Notices a window reports itself ----

let reported: Notice[] = [];
const listeners = new Set<() => void>();
/** Whether this window draws notices (the board's windows), else hands them to those that do. */
let drawsHere = false;
/** What this window handed on, by key: a clear goes out only for those, and a notice said the
 *  same way again doesn't go out again. */
const handedOn = new Map<string, string>();

function publish(next: Notice[]) {
  reported = next;
  listeners.forEach((tell) => tell());
}

/** Says this window draws notices, at the end of its accounts bar: its own, and those the other
 *  windows hand on, which have nowhere to show one. */
export function drawNoticesHere(): () => void {
  drawsHere = true;
  return onWindowNotice((m) => ('notice' in m ? reportNotice(m.notice) : clearNotice(m.clear)));
}

/** Says something in the background isn't working, until `clearNotice(key)`: something that
 *  failed without your asking for it, which a toast would say once and lose. One for a key; a
 *  window that doesn't draw notices hands it to those that do. */
export function reportNotice(n: Notice): void {
  if (!drawsHere) {
    const said = JSON.stringify(n);
    if (handedOn.get(n.key) === said) return;
    handedOn.set(n.key, said);
    emitNotice({ notice: n });
    return;
  }
  const at = reported.findIndex((r) => r.key === n.key);
  if (at >= 0 && noticeId(reported[at]) === noticeId(n) && reported[at].text === n.text && reported[at].until === n.until) return;
  publish(at >= 0 ? reported.map((r, i) => (i === at ? n : r)) : [...reported, n]);
}

/** A notice for something done in the background that failed: what it's about (`key`), a few
 *  words, and what didn't happen with the error after it. */
export function failedNotice(key: string, title: string, what: string, e: unknown): Notice {
  return { key, title, text: `${what}: ${errorText(e)}`, until: null };
}

/** Its end: called when what it told of works again, which is often, so it costs nothing
 *  unless there was one. */
export function clearNotice(key: string): void {
  if (!drawsHere) {
    if (handedOn.delete(key)) emitNotice({ clear: key });
    return;
  }
  if (reported.some((r) => r.key === key)) publish(reported.filter((r) => r.key !== key));
}

/** The notices this window reported, and those handed to it, as they stand. */
export function reportedNotices(): Notice[] {
  return reported;
}

/** The same, kept current, for showing with the board's. */
export function useReportedNotices(): Notice[] {
  return useSyncExternalStore((tell) => {
    listeners.add(tell);
    return () => listeners.delete(tell);
  }, reportedNotices);
}
