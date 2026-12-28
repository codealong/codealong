// The end of what waits on you, where the notch and the waiting window work through it one at a
// time (NotchSession.tsx, WaitingWork.tsx), and the main window's Queue page with nothing in it
// (QueuePage.tsx), as the iPhone's end page has it (EndView.swift). Opened with nothing waiting it
// says so; gone on from the last one it says nothing else waits, with how that one went, its check
// drawing in. What comes to wait on you next takes its place by itself (useWaitingQueue.ts
// `first`), so it says that too. In a window with room for it the sessions at work go round the
// check, one light each, over how many there are and the way to all of them: counted and not
// listed, since a list of them would go as soon as something waits. Under that, a tip on using
// Codealong, a new one each time it shows (Tip.tsx).

import type { CSSProperties } from 'react';
import { cx, Icon, StatusGlyph } from './primitives';
import { Tip } from './Tip';

/** How many sessions each ring round the check has room for, the nearest first. */
const RINGS = [3, 4, 5];

/** How many of the sessions at work go round on each ring. The next goes on the ring it leaves the
 *  most room on, so however many there are, they're spread out; past what the rings hold, the count
 *  under them says it alone. */
export function ringsOf(working: number): number[] {
  const on = RINGS.map(() => 0);
  const full = (ring: number) => (on[ring] + 1) / RINGS[ring];
  const room = RINGS.reduce((a, b) => a + b, 0);
  for (let i = 0; i < Math.min(working, room); i++) on[RINGS.reduce((best, _, ring) => (full(ring) < full(best) ? ring : best), 0)] += 1;
  return on;
}

/** The check, and round it a light for each session at work. */
function Orbits({ working }: { working: number }) {
  return (
    <div className={cx('ca-orbits', working === 0 && 'is-idle')} aria-hidden="true">
      {ringsOf(working).map((lights, ring) => (
        <span key={ring} className="ca-orbit" style={{ '--ring': ring } as CSSProperties}>
          {Array.from({ length: lights }, (_, i) => (
            <i key={i} style={{ rotate: `${(i * 360) / lights}deg` }} />
          ))}
        </span>
      ))}
      <Icon name="circle-check" size={40} stroke={1.25} className="ca-queue-end-mark" />
    </div>
  );
}

export function QueueEnd({ said, sessions, className }: {
  /** How the last one went, when dealing with it is what ended what waits (useWaitingQueue.ts
   *  `ended`); null when it opened on nothing. */
  said: string | null;
  /** Where there's room for them: how many sessions are at work, and what shows them all. */
  sessions?: { working: number; onShow: () => void };
  className?: string;
}) {
  return (
    <div className={cx('ca-queue-end', said !== null && 'is-through', sessions && 'is-roomy', className)} role="status">
      {sessions ? <Orbits working={sessions.working} /> : <Icon name="circle-check" size={28} className="ca-queue-end-mark" />}
      <h1 className="ca-queue-end-title">{said !== null ? 'Nothing else waits on you' : 'Nothing waits on you'}</h1>
      {said !== null && <p className="ca-queue-end-said">{said}</p>}
      <p className="ca-queue-end-hint">What waits on you next shows up here as it comes.</p>
      {sessions && (
        <button type="button" className="ca-queue-end-sessions" onClick={sessions.onShow}>
          {sessions.working > 0 && (
            <span className="ca-queue-end-working">
              <StatusGlyph status="working" title="" />
              <span>
                <b>{sessions.working}</b> {sessions.working === 1 ? 'session' : 'sessions'} working
              </span>
            </span>
          )}
          <span className="ca-queue-end-all">
            View all sessions
            <Icon name="chevron-right" size={14} />
          </span>
        </button>
      )}
      <Tip place="end" />
    </div>
  );
}
