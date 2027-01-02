// Where accounts can start on your other machines, for the quick panel: asked of the one a new
// session would start on once it's chosen, kept by machine, and asked again when what's kept is
// old. This machine's own is read where the panel opens (ui/Quick.tsx), from a copy as old at most.

import { useEffect, useState } from 'react';
import { deviceStartOptions } from './api';
import { errorText } from './report';
import { onStartMade } from './startsMade';
import type { StartOptions } from './types';

/** How long a read of where accounts can start is used without waiting for a new one. */
export const OPTIONS_FOR_MS = 60_000;
/** How long after another Mac didn't say where its accounts can start it's asked again. */
export const RETRY_MS = 5_000;

/** What a machine last said of where its accounts can start: when, and why not if it didn't,
 *  with what it said before that. */
export interface RemoteOptions {
  at: number;
  options: StartOptions | null;
  error: string | null;
}

/** Where the accounts of the machine `deviceNow` (its short id; null for this one) can start, and
 *  whom its Auto and groups would start now, asked of it while the panel is `shown` and again
 *  each minute, as a start goes, and five seconds after it failed to say: `remote` is undefined
 *  until it has answered. `askAgain` forgets
 *  a machine's answer, so it's asked afresh the next time it's the one chosen. */
export function useRemoteOptions(shown: boolean, deviceNow: string | null): { remote: RemoteOptions | undefined; askAgain: (device: string) => void } {
  // Where accounts can start on your other Macs, asked of each once it's chosen.
  const [remoteOptions, setRemoteOptions] = useState<Record<string, RemoteOptions>>({});
  const remote = deviceNow ? remoteOptions[deviceNow] : undefined;
  useEffect(() => {
    if (!shown || !deviceNow) return;
    const d = deviceNow;
    const ask = () =>
      void deviceStartOptions(d)
        .then((o) => setRemoteOptions((r) => ({ ...r, [d]: { at: Date.now(), options: o, error: null } })))
        .catch((e: unknown) => setRemoteOptions((r) => ({ ...r, [d]: { at: Date.now(), options: r[d]?.options ?? null, error: errorText(e) } })));
    const wait = remote ? remote.at + (remote.error ? RETRY_MS : OPTIONS_FOR_MS) - Date.now() : 0;
    const again = wait > 0 ? setTimeout(ask, wait) : undefined;
    if (wait <= 0) ask();
    return () => clearTimeout(again);
  }, [shown, deviceNow, remote]);
  // As a start goes, whatever's kept is from before it: asked again at once while the panel is up, and
  // as it next opens where a start put it away first, showing what was said meanwhile.
  useEffect(() => onStartMade(() => setRemoteOptions((r) => Object.fromEntries(Object.entries(r).map(([d, o]) => [d, { ...o, at: 0 }])))), []);
  const askAgain = (d: string) => setRemoteOptions(({ [d]: _, ...rest }) => rest);
  return { remote, askAgain };
}
