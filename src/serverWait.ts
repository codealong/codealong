// What a window's loading screen says while the app's start waits on Codealong's server (view.rs
// `ServerWait`), in place of only "Reading sessions…": a server starting, one of another build
// being replaced, or, the one that can go on for minutes, the server switching to this build in
// place. A switch to a new build took 755 s on 2026-12-03, and the windows said nothing but that
// they were reading sessions, which read as Codealong stuck. A switch can't be cut short without
// ending the agents and terminals it carries over (serve.rs `exec_waits`), so the screen says
// what's going on, for how long, and why it may be slow; once a switch has gone on a minute, past
// what any should take, it offers Start fresh, which ends the server and what it carries over for
// a fresh one (serve.rs `start_fresh`), so the app has a board in seconds. So does a server that
// runs but is too busy to answer (serve.rs `wait_out_busy`): starting another in its place ended
// one with its agents and terminals at a load of 690 (2026-12-08), so the app waits for it, says
// so, and offers Start fresh the same way.

import { clock } from './listening';
import type { Load, Notice, ServerWait } from './types';

/** How long a switch goes before the screen says how long it has taken: it usually takes seconds. */
export const SLOW_AFTER_MS = 15_000;

/** How long a switch goes before Start fresh is offered: a minute, where the app's own wait
 *  would once have given up on it (serve.rs `HAND_OVER_WAIT`). */
export const STOP_AFTER_MS = 60_000;

/** What Start fresh asks before it ends the server: one switching builds carries the agents and
 *  terminals over, one too busy to answer runs them. */
export function freshAsks(wait: ServerWait): string {
  const them = wait.kind === 'busy' ? 'the agents and terminals it runs' : 'the agents and terminals it’s carrying over';
  return `Start fresh ends Codealong’s server now, with ${them}, and starts a new one, so Codealong opens in seconds. Codealong carries their sessions on once it’s back.`;
}

/** Whether the screen offers Start fresh for `wait` at `now`: a switch, or a server too busy to
 *  answer, that can be stopped, gone on a minute. */
export function offersFresh(wait: ServerWait, now: number): boolean {
  return (wait.kind === 'switching' || wait.kind === 'busy') && wait.canStop && now - wait.since >= STOP_AFTER_MS;
}

/** What the screen says: a line in place of what it reads, and one under it in place of a tip. */
export interface WaitWords {
  what: string;
  detail: string | null;
}

/** Why a slow wait may be slow, from the machine's load: null when it's calm, or wasn't read. */
export function slowBecause(load: Load | null | undefined): string | null {
  if (!load) return null;
  if (load.memoryShort) return 'This machine is short on memory, which slows it down.';
  if (load.level === 'strained') return 'This machine is strained, which slows it down.';
  if (load.level === 'busy') return 'This machine is busy, which can slow it down.';
  return null;
}

/** The notices a window that already shows a board gives a server too busy to answer (the app's
 *  connection to it gone quiet), where no loading screen says so and its board stays, out of
 *  date: one saying what's going on, and once that has gone on a minute, one with Start fresh
 *  (notices.ts `noticeAction`), a notice of its own so it's said even where the first was
 *  dismissed. */
export const BUSY_NOTICE = 'server-busy';
export const BUSY_FRESH_NOTICE = 'server-busy-fresh';

/** The notice for `wait` at `now` in a window that shows a board: none but for a busy server. */
export function busyNotice(wait: ServerWait | null, now: number): Notice | null {
  if (wait?.kind !== 'busy') return null;
  const fresh = offersFresh(wait, now);
  const text = ['It’s running but too busy to answer, so what Codealong shows may be out of date. Your agents and terminals carry on in it.', slowBecause(wait.load), fresh ? freshAsks(wait) : null];
  return { key: fresh ? BUSY_FRESH_NOTICE : BUSY_NOTICE, title: 'Codealong’s server isn’t answering', text: text.filter(Boolean).join(' ') };
}

/** What the loading screen says of `wait` at `now`. */
export function waitWords(wait: ServerWait, now: number): WaitWords {
  const took = now - wait.since;
  const slow = took >= SLOW_AFTER_MS;
  const sofar = slow ? `${clock(took)} so far.` : null;
  const join = (...parts: (string | null)[]) => parts.filter(Boolean).join(' ') || null;
  switch (wait.kind) {
    case 'switching':
      return {
        what: 'Switching Codealong’s server to this build…',
        detail: join('Your agents and terminals carry on through it.', slow ? `${clock(took)} so far; it usually takes seconds.` : null, slow ? slowBecause(wait.load) : null),
      };
    case 'replacing':
      return { what: 'Replacing Codealong’s server with this build’s…', detail: join('The one another build ran is stopping first.', sofar) };
    case 'starting':
      return { what: 'Starting Codealong’s server…', detail: join(sofar, slow ? slowBecause(wait.load) : null) };
    case 'busy':
      // Seconds go by before a start finds it so, and a machine's load is what makes it so.
      return {
        what: 'Waiting for Codealong’s server to answer…',
        detail: join('It’s running but too busy to answer. Your agents and terminals carry on in it.', sofar, slowBecause(wait.load)),
      };
  }
}
