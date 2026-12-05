// What waits for a session's turn to end, under its conversation, over its box (schedules.ts
// `waitingRunsFor`): a schedule's run, or what was sent to a bot whose session it is, which goes
// once the turn ends or what the session asks is answered (schedules/mod.rs `holds_runs`). Each
// says where it's from and why it came, and offers Send now, into the turn as Send now on a message
// of yours, where its turn takes one (`steerable`, as its box's and its conversation's Send now) and
// it doesn't wait on you at a prompt, which what's sent would answer (runner.rs `sends_now`); and
// Drop, noted in its runs (`Op::SendWaiting`, `Op::DropWaiting`).

import { useState } from 'react';
import { scheduleOp } from '../api';
import { errorText, type Report } from '../report';
import type { WaitingRun } from '../schedules';
import { Button, Icon } from './primitives';

export function WaitingRuns({ runs, atPrompt, steerable, report }: { runs: readonly WaitingRun[]; atPrompt: boolean; steerable: boolean; report: Report }) {
  const [busy, setBusy] = useState<string | null>(null);
  if (runs.length === 0) return null;
  const act = (r: WaitingRun, send: boolean) => {
    setBusy(r.id);
    scheduleOp({ op: send ? 'send-waiting' : 'drop-waiting', id: r.id }).then(
      () => {
        setBusy(null);
        report.info(send ? `It goes into the session now: ${fromWords(r)}.` : `Dropped: ${fromWords(r)}.`);
      },
      (e: unknown) => {
        setBusy(null);
        report.error(errorText(e));
      },
    );
  };
  const goes = atPrompt ? 'Goes once what it waits on you for is answered' : 'Goes once its turn ends';
  return (
    <div className="ca-waitingruns" role="list" aria-label="What waits for its turn to end">
      {runs.map((r) => (
        <div key={r.id} className="ca-waitingrun" role="listitem">
          <div className="ca-waitingrun-head">
            <Icon name={r.kind === 'bot' ? 'robot' : 'clock'} size={12} />
            <span className="ca-waitingrun-from">{r.kind === 'bot' ? `Sent to ${r.name}` : `From the schedule “${r.name}”`}</span>
            {r.why.length > 0 && <span className="ca-waitingrun-why">{r.why.join('; ')}</span>}
          </div>
          {r.text.trim() && <p className="ca-waitingrun-text">{r.text.trim()}</p>}
          <div className="ca-waitingrun-foot">
            <span className="ca-meta">{goes}</span>
            {!atPrompt && steerable && (
              <Button variant="ghost" size="sm" icon="bolt" title="Send now: into the turn it’s taking, as Send now on a message of yours" disabled={busy === r.id} onClick={() => act(r, true)}>
                Send now
              </Button>
            )}
            <Button variant="ghost" size="sm" icon="trash" title="Drop it: it doesn’t go, and its runs say so" disabled={busy === r.id} onClick={() => act(r, false)}>
              Drop
            </Button>
          </div>
        </div>
      ))}
    </div>
  );
}

/** Where a waiting run comes from, in a few words. */
function fromWords(r: WaitingRun): string {
  return r.kind === 'bot' ? `what was sent to ${r.name}` : `the schedule “${r.name}”`;
}
