// The quick panel's rows and the pointer (Quick.tsx): moving onto a row selects it, and a click does
// it, unless it has only just come under a pointer that stayed put (aim.ts), when the click selects
// it and the next one does it.

import { useLayoutEffect, useRef, type MouseEvent, type RefObject } from 'react';
import { aimAfter, aimAfterChange, aimedAt, clickDoes, seatsAt, type Aim, type Seats } from '../aim';

export interface RowAimArgs {
  list: RefObject<HTMLDivElement | null>;
  /** The row the pointer was last moved onto, which an open and a scroll set too. */
  aim: { current: Aim | null };
  /** Counts opens: each lists its rows afresh. */
  opens: number;
  /** The row selected, and every row that can be. */
  active: string | null;
  keys: readonly string[];
  setActiveKey: (key: string) => void;
  activate: (key: string, alt: boolean) => void;
}

export function useRowAim({ list, aim, opens, active, keys, setActiveKey, activate }: RowAimArgs) {
  const seats = useRef<{ opens: number; rows: Seats }>({ opens, rows: new Map() });
  // Where each row sits, after every render: scrolling the list doesn't change it.
  useLayoutEffect(() => {
    const rows = Array.from(list.current?.querySelectorAll<HTMLElement>('[data-row]') ?? [], (el) => [el.dataset.row!, el.offsetTop] as const);
    const next = seatsAt(seats.current.opens === opens ? seats.current.rows : new Map(), rows, performance.now());
    seats.current = { opens, rows: next.seats };
    if (next.moved) aim.current = aimAfterChange(aim.current);
  });

  const clickRow = (key: string, e: MouseEvent) => {
    const since = seats.current.rows.get(key)?.since;
    if (clickDoes(aim.current, key, since === undefined ? 0 : performance.now() - since)) return activate(key, e.altKey);
    aim.current = aimedAt(key, e.screenX, e.screenY);
    setActiveKey(key);
  };
  const pointerAt = (e: MouseEvent) => {
    const key = (e.target as Element).closest('[data-row]')?.getAttribute('data-row') ?? null;
    const next = aimAfter(aim.current, key, e.screenX, e.screenY);
    aim.current = next.aim;
    if (next.moved && key && key !== active && keys.includes(key)) setActiveKey(key);
  };
  return { clickRow, pointerAt };
}
