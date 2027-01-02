// What uses this machine's CPU, as the server last had it (cpu.rs): each session with everything it
// runs, and what isn't any session's. Rows, a session's panel and the heartbeat's card all show it,
// so a window asks once for all of them, every ten seconds as the server looks, and only while it's
// shown and has something that says it. Sessions on your other machines aren't in it, so nothing is
// said of theirs.

import { useSyncExternalStore } from 'react';
import { cpuUse } from './api';
import { systemName } from './platform';
import type { CpuPart, CpuUse, SessionCpu } from './types';

const ASK_MS = 10_000;

let use: CpuUse | null = null;
let bySession: ReadonlyMap<string, SessionCpu> = new Map();
/** How many cores each session uses, as the list sorts them: to the tenth a row says, so that two
 *  a hair apart don't trade places at every reading. */
let coresBy: ReadonlyMap<string, number> = new Map();
let timer = 0;
let asking = false;
const listeners = new Set<() => void>();

function take(next: CpuUse | null): void {
  if (next?.asOf === use?.asOf) return;
  use = next;
  bySession = new Map(next?.sessions.map((s) => [s.key, s]));
  coresBy = new Map(next?.sessions.map((s) => [s.key, tenths(s.cores)]));
  listeners.forEach((l) => l());
}

function ask(): void {
  if (asking || document.hidden) return;
  asking = true;
  cpuUse()
    // Without an answer (a server from before it could say, or one starting) nothing is shown: an old
    // figure would pass for what's going on now.
    .then(take, () => take(null))
    .finally(() => (asking = false));
}

function subscribe(listener: () => void): () => void {
  if (listeners.size === 0) {
    ask();
    timer = window.setInterval(ask, ASK_MS);
    document.addEventListener('visibilitychange', ask);
  }
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
    if (listeners.size > 0) return;
    window.clearInterval(timer);
    document.removeEventListener('visibilitychange', ask);
  };
}

const unsubscribed = () => () => {};

/** What uses the CPU, or null while that isn't known. */
export function useCpuUse(): CpuUse | null {
  return useSyncExternalStore(subscribe, () => use);
}

/** What one session uses; null for one that uses nothing worth saying (`SAID`). */
export function useSessionCpu(key: string): SessionCpu | null {
  return useSyncExternalStore(subscribe, () => {
    const s = bySession.get(key);
    return s && tenths(s.cores) >= SAID ? s : null;
  });
}

/** How many cores one session uses, to a tenth: a row draws again only when that changes. */
export function useSessionCores(key: string): number {
  return useSyncExternalStore(subscribe, () => coresBy.get(key) ?? 0);
}

/** How many cores each session uses, for a list sorted by it (`on`); none for any other, which
 *  would be worked out again at each reading for nothing. */
export function useCoresBy(on: boolean): ReadonlyMap<string, number> | undefined {
  return useSyncExternalStore(on ? subscribe : unsubscribed, () => (on ? coresBy : undefined));
}

/** Under a tenth of a core nothing is said: an agent waiting for its model uses that. */
const SAID = 0.1;
/** From how much a row in a list says it. */
export const ROW_SAYS = 0.5;

const tenths = (cores: number): number => Math.round(cores * 10) / 10;

export const coresFigure = (cores: number): string => (tenths(cores) < SAID ? '<0.1' : tenths(cores).toFixed(1));

/** "1.2 cores". */
export const coresWords = (cores: number): string => `${coresFigure(cores)} cores`;

/** What one of a session's programs is called: its commands that came and went between two looks
 *  are known only by the time they took. */
export const programName = (p: CpuPart): string => p.name ?? 'Short commands';

/** How many sessions the heartbeat's card names. */
const MOST = 5;

/** The heartbeat card's rows: the sessions that use the most, and then everything else, so that
 *  they come to all the machine spends. */
export function cpuRows(u: CpuUse): { sessions: SessionCpu[]; rest: { name: string; cores: number }[] } {
  const sessions = u.sessions.filter((s) => s.title && tenths(s.cores) >= SAID).slice(0, MOST);
  const others = u.sessions.filter((s) => !sessions.includes(s));
  const system = systemName().replace(/^the/, 'The');
  const rest = [
    { name: `${others.length} other ${others.length === 1 ? 'session' : 'sessions'}`, cores: others.reduce((sum, s) => sum + s.cores, 0) },
    { name: 'Codealong', cores: u.codealong },
    ...u.apps.map((a) => ({ name: a.name ?? '', cores: a.cores })),
  ].filter((r) => tenths(r.cores) >= SAID);
  return { sessions, rest: [...rest, { name: `${system} and other apps`, cores: u.other }] };
}
