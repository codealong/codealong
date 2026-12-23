// The file the preview shows, and the ones it showed before it: Back and Forward go through them as
// they go through a window's sessions (history.ts, which has the rules), with the same keys. One you
// opened is a stop at once. One the arrows brought up is a stop once you've looked at it a moment, so
// Back from the end of a run through the pictures isn't each of them again. Kept only while the
// preview is up.

import { useEffect, useState } from 'react';
import { spotId } from '../../filePreview';
import { back, DWELL_MS, forward, NO_HISTORY, visit, type History } from '../../history';
import { useLatest } from '../../latest';
import type { PreviewAsk } from './filesHere';

export type FileStop = Omit<PreviewAsk, 'side'>;

/** A stop, to tell it from the others by: the same file from another line is one of its own. */
export const stopId = ({ at, line }: FileStop): string => `${spotId(at)}\n${line ?? ''}`;

interface Trail {
  shown: FileStop;
  history: History;
  /** What each stop in `history` shows. */
  stops: ReadonlyMap<string, FileStop>;
}

export interface FileHistory {
  shown: FileStop;
  /** What Back would show; null with nowhere to go. */
  back: FileStop | null;
  forward: FileStop | null;
  /** Shows a file: one you opened, or one the arrows are `passing`. */
  show: (stop: FileStop, passing?: boolean) => void;
  travel: (dir: 'back' | 'forward') => void;
  /** The one shown has been looked at (`useLookedAt`). */
  looked: () => void;
}

const ANY = () => true;

export function useFileHistory(first: () => FileStop): FileHistory {
  const [trail, setTrail] = useState<Trail>(() => {
    const shown = first();
    return { shown, history: visit(NO_HISTORY, stopId(shown)), stops: new Map([[stopId(shown), shown]]) };
  });
  const { history, stops } = trail;
  const id = stopId(trail.shown);
  const ways = { back: back(history, id, ANY), forward: forward(history, id, ANY) };
  const stopAt = (to: History | null) => (to && stops.get(to.keys[to.at])) ?? null;
  return {
    shown: trail.shown,
    back: stopAt(ways.back),
    forward: stopAt(ways.forward),
    show: (stop, passing = false) =>
      setTrail((t) => ({
        shown: stop,
        // One you went on from by opening another was looked at too, however the arrows came to it.
        history: passing ? t.history : visit(visit(t.history, stopId(t.shown)), stopId(stop)),
        stops: new Map(t.stops).set(stopId(stop), stop),
      })),
    travel: (dir) => {
      const to = ways[dir];
      const shown = stopAt(to);
      if (to && shown) setTrail((t) => ({ ...t, shown, history: to }));
    },
    looked: () =>
      setTrail((t) => {
        const history = visit(t.history, stopId(t.shown));
        return history === t.history ? t : { ...t, history };
      }),
  };
}

/** Makes the file shown a stop once it has been `there` to look at for a moment: one still on its
 *  way from another machine, or that macOS protects, hasn't shown yet. */
export function useLookedAt({ shown, looked }: FileHistory, there: boolean): void {
  const id = stopId(shown);
  const now = useLatest(looked);
  useEffect(() => {
    if (!there) return;
    const timer = window.setTimeout(() => now.current(), DWELL_MS);
    return () => window.clearTimeout(timer);
  }, [id, there, now]);
}
