// What a talk with your queue is about to do as you (the engine's call/queue/desk.rs `Act`): each thing
// in words, and Cancel, which fills as the time you have to press it runs out. It stands still while
// you speak, since what you're saying may be to stop it. Now has it done at once. In the call window,
// over whichever app you're in, and on the Queue page (asked 2026-12-27).

import { useState, type CSSProperties } from 'react';
import { callQueue } from '../api';
import { actGone } from '../queueTalk';
import { errorText } from '../report';
import type { CallAct, CallNow } from '../types';
import { Button, cx } from './primitives';

export function CallActs({ call, onFailed }: { call: Pick<CallNow, 'id' | 'queue'>; onFailed?: (why: string) => void }) {
  const acts = call.queue?.acts ?? [];
  if (acts.length === 0) return null;
  const ask = (how: { cancel: string } | { now: string }) => void callQueue({ call: call.id, ...how }).catch((e: unknown) => onFailed?.(errorText(e)));
  return (
    <ul className="ca-callacts" aria-label="About to happen">
      {acts.map((a) => (
        // Its time standing still, or going on again, is drawn anew from where it is.
        <ActRow key={`${a.id}:${a.at}:${a.held}`} act={a} onCancel={() => ask({ cancel: a.id })} onNow={() => ask({ now: a.id })} />
      ))}
    </ul>
  );
}

function ActRow({ act, onCancel, onNow }: { act: CallAct; onCancel: () => void; onNow: () => void }) {
  // Read once, as it's drawn: its bar runs on from there by itself, and would skip ahead if it were
  // told anew as each word that's said draws this again.
  const [gone] = useState(() => actGone(act, Date.now()));
  const time = { '--act-for': `${act.forMs}ms`, '--act-gone': `${-gone}ms` } as CSSProperties;
  return (
    <li className="ca-callact">
      <span className="ca-callact-label" title={act.label}>
        {act.label}
      </span>
      <Button variant="ghost" size="sm" title="Do it now, without waiting" onClick={onNow}>
        Now
      </Button>
      <button type="button" className={cx('ca-callact-cancel', act.held && 'is-held')} style={time} aria-label={`Cancel: ${act.label}`} title={act.held ? 'Waiting while you speak' : 'Stops it, until the bar is full'} onClick={onCancel}>
        <span className="ca-callact-fill" aria-hidden="true" />
        <span className="ca-callact-word">Cancel</span>
      </button>
    </li>
  );
}
