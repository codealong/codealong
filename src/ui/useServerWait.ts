// What the app's start waits on, for a loading screen to say (serverWait.ts): heard as it changes,
// read once the listener is on (so a window that opened after it began still has it), and read
// again every few seconds while it lasts, for the machine's load now. Null where the window isn't
// waiting on the server's board.

import { useEffect, useState } from 'react';
import { onServerWait, serverWait } from '../api';
import { clearNotice, reportNotice } from '../notices';
import { BUSY_FRESH_NOTICE, BUSY_NOTICE, busyNotice } from '../serverWait';
import type { ServerWait } from '../types';

/** Says a server too busy to answer in a notice (`busyNotice`) while `on`, the window showing a
 *  board and so no loading screen, as of `now`; takes it back once the wait is over. */
export function useBusyNotice(on: boolean, now: number): void {
  const wait = useServerWait(on);
  useEffect(() => {
    const n = busyNotice(wait, now);
    for (const key of [BUSY_NOTICE, BUSY_FRESH_NOTICE]) if (key !== n?.key) clearNotice(key);
    if (n) reportNotice(n);
  }, [wait, now]);
  useEffect(
    () => () => {
      clearNotice(BUSY_NOTICE);
      clearNotice(BUSY_FRESH_NOTICE);
    },
    [],
  );
}

/** How often a wait is read again, for the load it says. */
const AGAIN_MS = 10_000;

/** What the start waits on while `on` (the window has no board yet); null otherwise. */
export function useServerWait(on: boolean): ServerWait | null {
  const [wait, setWait] = useState<ServerWait | null>(null);
  useEffect(() => {
    if (!on) return;
    let live = true;
    // Each push and each read is counted, and a read's answer is taken only when nothing came
    // since it was asked: one asked before a push (Start fresh's, or the board in) would put back
    // the wait it ended.
    let count = 0;
    const take = (w: ServerWait | null) => {
      count += 1;
      if (live) setWait(w);
    };
    const read = () => {
      const asked = ++count;
      // A read that fails leaves what was heard: the screen says it's reading sessions meanwhile.
      void serverWait().then(
        (w) => {
          if (live && asked === count) setWait(w);
        },
        () => {},
      );
    };
    const stop = onServerWait(take, read);
    const again = window.setInterval(read, AGAIN_MS);
    return () => {
      live = false;
      stop();
      window.clearInterval(again);
    };
  }, [on]);
  return on ? wait : null;
}
