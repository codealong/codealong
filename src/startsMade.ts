// Says in this window that a session was started, so what goes by whom Auto starts next is read
// again: a group that takes turns, or paces its accounts by who's at work, moves on with each start.

const heard = new Set<() => void>();

/** A start went through (api/sessions.ts). */
export function startMade(): void {
  heard.forEach((f) => f());
}

/** Hears of each start from this window, until what's returned is called. */
export function onStartMade(f: () => void): () => void {
  heard.add(f);
  return () => void heard.delete(f);
}
