// A conversation read on as its session's record grows (the engine's reading.rs), rather than once
// a board says the session did something, a second or more later.

import { useEffect } from 'react';
import { onRecordGrew } from './api';
import { useLatest } from './latest';

/** How long after one read the next starts at the soonest: a turn can write many lines a second. */
export const PACE_MS = 100;

/** Has `read` read what's new in the session `key` each time its record grows, one read at a time:
 *  what's written while one is on its way is read after it. Not in a window nobody sees, which
 *  reads as its next board shows (useBoard.ts). */
export function useRecordGrew(key: string, read: () => Promise<unknown>): void {
  const readNow = useLatest(read);
  useEffect(() => {
    let going = false;
    let more = false;
    let timer = 0;
    const ask = () => {
      if (document.hidden) return;
      more = going;
      if (going) return;
      going = true;
      const over = () => {
        timer = window.setTimeout(() => {
          going = false;
          if (more) ask();
        }, PACE_MS);
      };
      readNow.current().then(over, over);
    };
    const off = onRecordGrew((k) => k === key && ask());
    return () => {
      off();
      more = false;
      window.clearTimeout(timer);
    };
  }, [key, readNow]);
}
