// Which session the main window asks whether to delete (ui/DeleteSessionDialog.tsx), and what it
// says Delete does. Its menu's Delete… opens it (menus.ts `SessionCan.deleteSession`) from wherever
// the session shows, without each handing a setter down: the dialog's host listens
// (MainDialogs.tsx). Delete is the engine's Archive and then some (actions/done.rs `Leave::Delete`).

import { useSyncExternalStore } from 'react';
import { HARNESS_WORD } from './harness';
import type { Session } from './types';

let asked: Session | null = null;
const listeners = new Set<() => void>();

/** Asks whether to delete `s`. */
export function openSessionDelete(s: Session): void {
  asked = s;
  listeners.forEach((l) => l());
}

/** Closes it. */
export function closeSessionDelete(): void {
  asked = null;
  listeners.forEach((l) => l());
}

function subscribe(l: () => void): () => void {
  listeners.add(l);
  return () => listeners.delete(l);
}

/** The session it's asking about now, if any. */
export function useSessionDelete(): Session | null {
  return useSyncExternalStore(
    subscribe,
    () => asked,
    () => asked,
  );
}

/** What Delete does to `s`, said before you say so: its conversation goes from its harness and
 *  Codealong for good, after it ends as Archive ends it, work under way stopped. */
export function deleteWords(s: Pick<Session, 'harness' | 'status' | 'ownWorktree'>): string {
  const gone = `Its conversation is deleted from ${HARNESS_WORD[s.harness]} and from Codealong for good: it can’t be resumed or found again.`;
  const stops = s.status === 'working' ? ' What it’s doing now stops.' : '';
  const ends = s.ownWorktree ? ' It closes, and the worktree made for it goes unless something in it would be lost.' : ' It closes where Codealong can close it.';
  return `${gone}${stops}${ends}`;
}
