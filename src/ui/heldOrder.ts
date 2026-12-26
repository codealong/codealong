// The order of Sessions, held while your pointer moves over it. A push that puts a session under
// another heading as you go to click a row put another row under the pointer. So while the pointer
// is moving over the list its rows stay in the order you're reading them in, each still saying
// what it does now, and the new order comes once it rests, or after a moment however long it
// moves (asked 2026-12-25). What you do yourself shows at once.

import { useEffect, useMemo, useRef, useState } from 'react';

/** How long after its last move the pointer still counts as on its way to a row. */
export const MOVING_MS = 500;
/** How long an order is held at most. */
export const HOLD_MS = 2_000;

let movedAt = -Infinity;

/** The pointer moved over the list. */
export function noteListMove(): void {
  movedAt = Date.now();
}

/** A section as the list has it: a heading, and its rows in order. */
interface Section<R> {
  id: string;
  rows: R[];
}

/** `was`'s order with what `now` has in its rows: a row that's gone goes, and one that's new
 *  waits for the new order. */
export function heldSections<R extends { key: string }, S extends Section<R>>(was: readonly S[], now: readonly S[]): S[] {
  const rows = new Map(now.flatMap((s) => s.rows.map((r) => [r.key, r] as const)));
  return was
    .map((s) => ({
      ...s,
      // Where it's listed is the held order's: under which session, and how deep.
      rows: s.rows.flatMap((r) => {
        const fresh = rows.get(r.key);
        return fresh ? [{ ...r, ...fresh, ...placed(r) }] : [];
      }),
    }))
    .filter((s) => s.rows.length > 0);
}

/** Where a row is listed under another, as it says itself (SessionsView.tsx `SessionItem`). */
function placed(r: object): { nested?: boolean; depth?: number; elsewhere?: boolean } {
  const { nested, depth, elsewhere } = r as { nested?: boolean; depth?: number; elsewhere?: boolean };
  return { nested, depth, elsewhere };
}

const orderOf = <R extends { key: string }>(sections: readonly Section<R>[]) => sections.map((s) => `${s.id}:${s.rows.map((r) => r.key).join(' ')}`).join('\n');

/** The sections to list: `now`, or while the pointer moves over the list, in the order they were
 *  listed in last. `scene` is what you chose to see and what you've just done, which is never
 *  held. */
export function useHeldOrder<R extends { key: string }, S extends Section<R>>(now: S[], scene: readonly unknown[]): S[] {
  const last = useRef<{ sections: S[]; order: string; scene: readonly unknown[]; since: number | null }>({ sections: now, order: '', scene, since: null });
  const [woken, wake] = useState(0);
  const listed = useMemo(() => {
    const was = last.current;
    const order = orderOf(now);
    const at = Date.now();
    const sameScene = was.scene.length === scene.length && was.scene.every((x, i) => x === scene[i]);
    const since = was.since ?? at;
    const holds = sameScene && was.order !== '' && order !== was.order && at - movedAt < MOVING_MS && at - since < HOLD_MS;
    const sections = holds ? heldSections<R, S>(was.sections, now) : now;
    last.current = { sections, order: holds ? was.order : order, scene, since: holds ? since : null };
    return sections;
    // `scene` is as many things as its caller names, always the same ones.
    // oxlint-disable-next-line react-hooks/exhaustive-deps
  }, [now, woken, ...scene]);
  const { since } = last.current;
  useEffect(() => {
    if (since === null) return;
    const until = Math.min(movedAt + MOVING_MS, since + HOLD_MS);
    const timer = window.setTimeout(() => wake((n) => n + 1), Math.max(0, until - Date.now()) + 10);
    return () => window.clearTimeout(timer);
  }, [since, listed, woken]);
  return listed;
}
