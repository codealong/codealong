// Words that change often, shown at a pace you can read: what a working session is doing changes
// with each call it makes, several a second at times, and a list of them flickered.

import { useEffect, useRef, useState } from 'react';

/** How long a row's words stay before the next. */
export const CALM_MS = 2_000;

/** `words`, or the ones before them until those have shown for CALM_MS: then the latest. Words
 *  that say another thing altogether (`of`) show at once, as a session that stopped working. */
export function useCalm<T>(words: T, of: string): T {
  const shown = useRef({ words, of, at: Date.now() });
  const [, wake] = useState(0);
  const now = Date.now();
  if (shown.current.of !== of || (shown.current.words !== words && now - shown.current.at >= CALM_MS)) shown.current = { words, of, at: now };
  const { at } = shown.current;
  const late = shown.current.words !== words;
  useEffect(() => {
    if (!late) return;
    const timer = window.setTimeout(() => wake((n) => n + 1), Math.max(0, at + CALM_MS - Date.now()) + 10);
    return () => window.clearTimeout(timer);
  }, [late, at]);
  return shown.current.words;
}
