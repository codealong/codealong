// A schedule's runs, at the foot of its panel (SchedulePanel.tsx). Over them, beside their label, a
// tick for each, the oldest first, so how it's been going reads at a glance: what went as it should
// is quiet, and what waits, did nothing or failed stands out. Under it a line for each, the newest
// first: its day where the day changes, its time, how it went, and why where that says more than
// its time (a watch's find, an event, Run now), else what it said; its session a click away at the
// end. Times in a row skipped for the same reason are one line, with how many and since when. A press on a line opens it to all there is: what it said in full (a command's output), why it
// ran, the machine it ran on and the minute. The latest few are listed, the rest a click away.

import { useState } from 'react';
import { absolute } from '../format';
import { OUTCOME_TONE, OUTCOME_WORD, runClock, runDay, runReason, runTimes } from '../schedules';
import type { Lane, ScheduleItem, Session } from '../types';
import { cx, SessionGlyph } from './primitives';

type Run = ScheduleItem['runs'][number];

/** The runs listed until the rest are asked for. */
const SHOWN = 6;

/** A run's key in the list: two never run at the same moment for the same reason. One that stands
 *  for several goes by the first, so it stays open as the next joins it. */
const keyOf = (r: Run) => (r.since != null ? `since-${r.since}` : `${r.at}-${r.why}`);

/** How it went, in words: `Skipped 12 times since 13:05`. */
const howItWent = (r: Run, now: number) => [OUTCOME_WORD[r.outcome], runTimes(r, now)].filter(Boolean).join(' ');

/** What a run's line says after how it went: why it ran, where that says more than its time, else
 *  the first line of what it said. */
function runText(r: Run): string {
  return runReason(r.why).line ?? r.said.split('\n')[0];
}

/** How each run went, a tick for each, the oldest first. */
function RunTicks({ runs, now }: { runs: Run[]; now: number }) {
  return (
    <span className="ca-schedticks" aria-hidden="true">
      {[...runs].reverse().map((r) => (
        <span key={keyOf(r)} className={cx('ca-schedtick', `is-${OUTCOME_TONE[r.outcome]}`)} title={`${howItWent(r, now)}, ${runDay(r.at, now).toLowerCase()} at ${runClock(r.at)}: ${runText(r)}`} />
      ))}
    </span>
  );
}

export interface ScheduleRunsProps {
  runs: Run[];
  /** Run now was asked for and it hasn't run yet. */
  asked: number;
  now: number;
  sessionOf: (key: string) => { lane: Lane; session: Session } | null;
  onShowSession: (lane: Lane, session: Session) => void;
}

/** All there is to say of a run, under its line once it's opened. */
function RunMore({ r, why, late }: { r: Run; why: string | null; late: boolean }) {
  return (
    <div className="ca-schedlog-detail">
      {r.said && <p className="ca-schedlog-said">{r.said}</p>}
      {why && <p className="ca-schedlog-cause">{/^its /.test(why) ? `For ${why}` : `Because: ${why}`}</p>}
      {r.pending && <p className="ca-schedlog-cause">Its session hasn’t shown yet.</p>}
      <p className="ca-schedlog-cause">
        {absolute(r.at)}
        {late && r.due != null && `, late for ${runClock(r.due)}`}
        {r.since != null && `, the latest of ${r.times} since ${absolute(r.since)}`}
        {r.machine && `, on ${r.machine}`}
      </p>
    </div>
  );
}

export function ScheduleRuns({ runs, asked, now, sessionOf, onShowSession }: ScheduleRunsProps) {
  const [all, setAll] = useState(false);
  const [open, setOpen] = useState<string | null>(null);
  const shown = all ? runs : runs.slice(0, SHOWN);
  return (
    <section className="ca-insp-sec ca-schedlog-sec">
      <div className="ca-schedlog-head">
        <h4 className="ca-label">Runs</h4>
        {runs.length > 2 && <RunTicks runs={runs} now={now} />}
      </div>
      {runs.length === 0 && <p className="ca-schedinsp-note">{asked > 0 ? 'Asked to run: it runs in a few seconds.' : 'It hasn’t run yet.'}</p>}
      <ol className="ca-schedlog">
        {shown.map((r, i) => {
          const key = keyOf(r);
          const day = runDay(r.at, now);
          const { why, late } = runReason(r.why);
          const times = runTimes(r, now);
          const isOpen = open === key;
          const found = r.session ? sessionOf(r.session) : null;
          return (
            <li key={key} className={cx('ca-schedlog-run', `is-${r.outcome}`, `is-${OUTCOME_TONE[r.outcome]}`, isOpen && 'is-open')}>
              <button type="button" className="ca-schedlog-line" aria-expanded={isOpen} title={isOpen ? undefined : `${absolute(r.at)}: ${r.said || r.why}`} onClick={() => setOpen(isOpen ? null : key)}>
                <span className="ca-schedlog-dot" aria-hidden="true" />
                {/* The day once, on its first run. */}
                <span className="ca-schedlog-day">{i === 0 || runDay(shown[i - 1].at, now) !== day ? day : ''}</span>
                <span className="ca-schedlog-at">{runClock(r.at)}</span>
                <span className="ca-schedlog-what">
                  <b>{OUTCOME_WORD[r.outcome]}</b>
                  {times && <span className="ca-schedlog-times">{times}</span>}
                  {late && <span className="ca-schedlog-late">late</span>}
                  <span className="ca-schedlog-why">{runText(r)}</span>
                </span>
                {r.machine && <span className="ca-schedlog-on">on {r.machine}</span>}
              </button>
              {found ? (
                <button type="button" className="ca-quiet ca-schedlog-session" title={`Show “${found.session.title}”`} onClick={() => onShowSession(found.lane, found.session)}>
                  <SessionGlyph s={found.session} size={11} />
                  <span>{found.session.title}</span>
                </button>
              ) : (
                r.pending && <span className="ca-schedlog-session is-pending">Starting…</span>
              )}
              {isOpen && <RunMore r={r} why={why} late={late} />}
            </li>
          );
        })}
      </ol>
      {runs.length > SHOWN && (
        <button type="button" className="ca-linkbtn ca-schedlog-all" onClick={() => setAll(!all)}>
          {all ? 'Show only the latest' : `Show ${runs.length - SHOWN} earlier ${runs.length - SHOWN === 1 ? 'run' : 'runs'}`}
        </button>
      )}
    </section>
  );
}
