// A schedule's time read back as it's written (schedules/mod.rs `times`): in words, with its next few
// times, or why it can't be. New schedule shows it (ui/ScheduleDialog.tsx), and New bot
// (ui/BotNew.tsx).

import { useEffect, useState } from 'react';
import { scheduleTimes } from './api';
import type { ScheduleTimes } from './types';

/** How long what's written stands still before it's read. */
const SETTLES_MS = 200;

/** What `rule` comes to, once it has stood still a moment; none for no rule, or while it's read the
 *  first time. */
export function useRuleTimes(rule: string | null): ScheduleTimes | null {
  const [times, setTimes] = useState<ScheduleTimes | null>(null);
  useEffect(() => {
    if (rule === null) return setTimes(null);
    let live = true;
    const t = setTimeout(() => {
      scheduleTimes(rule).then(
        (r) => live && setTimes(r),
        // The preview is a help, not the check: saving says what's wrong.
        () => live && setTimes(null),
      );
    }, SETTLES_MS);
    return () => {
      live = false;
      clearTimeout(t);
    };
  }, [rule]);
  return times;
}

/** A time a rule names next, as the previews write it: `Tue, Dec 29, 9:00 AM`. */
export function nextTime(ms: number): string {
  return new Date(ms).toLocaleString(undefined, { weekday: 'short', month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' });
}
