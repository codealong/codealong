// Talking with everything that waits on you, as the main window's Queue page follows it
// (ui/QueuePage.tsx; the engine's call/queue.rs): the call window has the microphone and the voice
// (ui/Call.tsx), and tells nobody but the engine, which says how the talk stands to every window. The
// page shows the row the talk is on, and a row you pick there takes the talk to it.

import { useEffect, useRef, useSyncExternalStore } from 'react';
import { callQueue, onCall } from './api';
import { useLatest } from './latest';
import { ALL_PROJECTS } from './quick';
import type { CallAct, CallNow } from './types';

/** Who a talk with what waits on you is with, in place of a session's key: a project's, or all of it. */
export const queueWith = (project: string): string => (project === ALL_PROJECTS ? 'queue' : `queue:${project}`);

/** Whether a call is one with the queue, whoever's. */
export const isQueueTalk = (call: Pick<CallNow, 'with'>): boolean => call.with === 'queue' || call.with.startsWith('queue:');

/** How much of an act's time has gone by `now`, of `forMs`: what its button's bar has filled. It stands
 *  still while the act is held. */
export function actGone(act: Pick<CallAct, 'forMs' | 'leftMs' | 'at' | 'held'>, now: number): number {
  const left = act.held ? act.leftMs : act.leftMs - Math.max(0, now - act.at);
  return Math.min(act.forMs, Math.max(0, act.forMs - left));
}

/** What was still on its way as a talk was ended, as the engine says it of one that ends by itself
 *  (desk.rs `undone`): it wasn't done. */
export function undone(labels: string[]): string {
  const said = labels.map((l) => `“${l.replace(/\.$/, '')}”`);
  return `${said.join(' and ')} ${said.length === 1 ? 'wasn’t' : 'weren’t'} done`;
}

let on: CallNow | null = null;
let watching = false;
const seers = new Set<() => void>();

/** Follows the talk from the first page that asks for as long as the window is up, so one you left
 *  the page during is still on as you come back. */
function watch(seen: () => void): () => void {
  seers.add(seen);
  if (!watching) {
    watching = true;
    onCall((call) => {
      if (!isQueueTalk(call)) return;
      on = call.ended ? null : call;
      for (const tell of seers) tell();
    });
  }
  return () => seers.delete(seen);
}

/** The talk with the queue that's on, whoever's window it's in. */
export function useQueueTalk(): CallNow | null {
  return useSyncExternalStore(watch, () => on);
}

/** Keeps the page and the talk on one row: `show` shows the talk's as it comes to it, when it's among
 *  the page's (`keys`), and one that comes to be shown any other way (a click, Next, one dealt with on
 *  its card) has the talk go there. */
export function useFollowTalk(talk: CallNow | null, keys: string[], shown: string | null, show: (key: string) => void): void {
  const id = talk?.id ?? null;
  const at = talk?.queue?.at ?? null;
  // One of another project's, or not on the page's board yet, isn't followed until it's here.
  const here = at && keys.includes(at) ? at : null;
  const was = useRef<{ id: string | null; here: string | null; shown: string | null }>({ id: null, here: null, shown: null });
  const showNow = useLatest(show);
  useEffect(() => {
    // A page that has only come up picks its first row by itself, then goes to the talk's.
    if (!shown) return;
    const before = was.current;
    was.current = { id, here, shown };
    if (!id) return;
    if (here && (here !== before.here || id !== before.id)) {
      if (here !== shown) showNow.current(here);
      return;
    }
    // Beginning a talk takes it nowhere: only a row that has come to be shown since does.
    if (id !== before.id || shown === before.shown || shown === at) return;
    // Over, or gone from what waits: the talk stays where it is.
    void callQueue({ call: id, show: shown }).catch(() => {});
  }, [id, at, here, shown, showNow]);
}
