// Stopping the turn a reply box's session is taking, or its open side conversation's: the box's
// Stop button, ⌘. and Escape twice (SessionReply.tsx).

import { useEffect, useRef, useState } from 'react';
import { sessionCancel, sideStop } from '../api';
import { addToDraft, sideDraft } from '../drafts';
import { stoppable } from '../lanes';
import { REPLY_CHORDS } from '../menus';
import { chordPressed } from '../platform';
import { errorText } from '../report';
import { useSideRunning } from '../side';
import type { Session } from '../types';
import { dialogUp } from './focusTrap';
import { stopTimedOutNote, type Note } from './replyWays';

/** How long a Stop waits for the turn to end before saying it hasn't. */
const STOP_WAIT_MS = 8000;
/** How long after an Escape in the box a second one stops its turn. */
const STOP_AGAIN_MS = 2000;

/** Stop control shared by a session's composer and its open side conversation: tracks `stopping`
 *  (with `STOP_WAIT_MS` timeout), double-Escape arming (`STOP_AGAIN_MS`), and the window-wide `⌘.`
 *  chord. Stopping a side conversation drains and returns any queued questions to its draft box. */
export function useStopControl(s: Session, aside: boolean, setNote: (n: Note | null) => void, draftOnly?: boolean) {
  const sideRun = useSideRunning(s.key);
  const canStop = !draftOnly && (aside ? sideRun.running : stoppable(s));
  const hosted = !!s.hosted;
  const [stopping, setStopping] = useState(false);
  useEffect(() => {
    if (!stopping) return;
    if (!canStop) {
      setStopping(false);
      return;
    }
    const t = window.setTimeout(() => {
      setStopping(false);
      setNote({ text: aside ? 'It hasn’t stopped yet. Press Stop again to end its copy.' : stopTimedOutNote({ hosted }), error: true });
    }, STOP_WAIT_MS);
    return () => window.clearTimeout(t);
  }, [stopping, canStop, hosted, aside, setNote]);
  const stop = () => {
    if (stopping) return;
    setStopping(true);
    setNote(null);
    if (aside) {
      sideStop(s.key, sideRun.from).then(
        (returned) => {
          if (returned.length > 0) addToDraft(sideDraft(s.key), returned.join('\n\n'), true);
        },
        (e: unknown) => {
          setStopping(false);
          setNote({ text: errorText(e), error: true });
        },
      );
      return;
    }
    sessionCancel(s.key).then(
      (said) => setNote({ text: said, error: false }),
      (e: unknown) => {
        setStopping(false);
        setNote({ text: errorText(e), error: true });
      },
    );
  };
  const stopNow = useRef(stop);
  stopNow.current = stop;
  // An Escape while it can be stopped, waiting on a second to stop it.
  const [escaped, setEscaped] = useState(false);
  const stopsAgain = escaped && canStop && !stopping;
  // It's taken back once that's long ago, or the turn has ended, so the next turn's first Escape
  // doesn't stop it.
  useEffect(() => {
    if (!escaped) return;
    if (!canStop) {
      setEscaped(false);
      return;
    }
    const t = window.setTimeout(() => setEscaped(false), STOP_AGAIN_MS);
    return () => window.clearTimeout(t);
  }, [escaped, canStop]);
  // ⌘. stops it too, as it stops things in the Mac's own apps, wherever the focus is in the window.
  useEffect(() => {
    if (!canStop) return;
    const onKey = (e: KeyboardEvent) => {
      if (!chordPressed(REPLY_CHORDS.stop, e) || e.defaultPrevented || dialogUp()) return;
      e.preventDefault();
      stopNow.current();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [canStop]);
  return { sideRun, canStop, stopping, stop, stopsAgain, setEscaped };
}
