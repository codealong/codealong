// The end of a conversation on another of your devices while nothing reaches it (away.ts): a line
// across saying what became of the device and since when, and under it what that means for what
// shows above. A session's (SessionThread.tsx) and a bot's (BotConversation.tsx) say it the same.

import { useState, type ReactNode } from 'react';
import { showMain } from '../api';
import { awayLine, awayMeans, type Away, type AwayShown } from '../away';
import { useLatest } from '../latest';
import type { Session, TranscriptItem } from '../types';
import { Said } from './ThreadRows';
import { Reading } from './Tip';

/** Whether a conversation's device is away, as an answer that lands late finds it too (`awayNow`),
 *  and whether it has been since the conversation was shown (`cut`): it ends on the box below from
 *  then on, so what comes in above once it's back doesn't move what you're reading. */
export function useCutOff(away: Away | null): { isAway: boolean; awayNow: { readonly current: boolean }; cut: boolean } {
  const isAway = !!away;
  const [cut, setCut] = useState(isAway);
  if (isAway && !cut) setCut(true);
  return { isAway, awayNow: useLatest(isAway), cut };
}

/** Nothing while it can be reached. */
export function AwayLine({ away, shown, working = false, now }: { away: Away | null; shown: AwayShown; working?: boolean; now: number }) {
  if (!away) return null;
  const means = awayMeans(away, shown, working);
  return (
    <div className="ca-thread-away" role="status">
      <div className="ca-thread-away-line">
        <span>{awayLine(away, now)}</span>
      </div>
      {means && (
        <p>
          {means.text}
          {means.devices && (
            <>
              {' '}
              <button type="button" className="ca-linkbtn" title="Show Devices in Settings" onClick={() => void showMain({ kind: 'settings', section: 'devices' })}>
                Devices…
              </button>
            </>
          )}
        </p>
      )}
    </div>
  );
}

/** When a session said its last words, as the board has them. */
export function saidAt(s: Pick<Session, 'status' | 'statusSince' | 'lastActivity'>): number {
  return (s.status !== 'working' && s.statusSince) || s.lastActivity || 0;
}

/** A session's conversation where nothing of it was read here before its device went away, and as
 *  it's read once that's back (`reading`): its last words, which the board has, as its reply stands
 *  in the conversation; and what `children` say about it, which needs none of its record. */
export function LastWords({ session: s, away, reading, now, children }: { session: Session; away: Away | null; reading: boolean; now: number; children?: ReactNode }) {
  const item: TranscriptItem = { at: saidAt(s), kind: 'agent', text: s.excerpt ?? '', failed: false, cursor: 0, n: 0 };
  return (
    <div className="ca-thread is-away">
      {reading && <Reading what="Reading the conversation…" place="session" late />}
      {s.excerpt && <Said item={item} now={now} who={s.account} foot={item.at} />}
      {children}
      <AwayLine away={away} shown={s.excerpt ? 'words' : 'nothing'} now={now} />
    </div>
  );
}
