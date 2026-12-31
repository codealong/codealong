// New session as the main window keeps it (App.tsx; newSession.ts has the rules): Sessions' panel
// shows it in place of the selected row's until another row is picked, and once sent, until the board
// lists the session it started, which then takes its place with the cursor in its box. One the quick
// panel sent already starts as it opens.

import { useEffect, useState } from 'react';
import { startedAhead } from './ahead';
import { startFromQuick, type Reveal } from './api';
import { moveDraft, readDraft, restoreDraft, writeDraft } from './drafts';
import { useLatest } from './latest';
import { forOpen, listedIn, NEW_DRAFT, NEW_SESSION_WAIT_MS, newSessionAfter, newSessionDraft, type NewSession, type NewSessionShown, type SentStart } from './newSession';
import { errorText, type Report } from './report';
import type { Board, Lane, Started } from './types';

/** What the window has for it. */
export interface NewSessionInput {
  /** The row selected, by its key: the new session shows in its place. */
  selectedKey: string | null;
  board: Board | null;
  /** Other devices' worktrees, where a session started there is listed. */
  deviceLanes: Lane[];
  /** Shows a session in Sessions, as another window asks for one. */
  reveal: { readonly current: (r: Reveal) => void };
  /** The row whose box takes the cursor. */
  setBoxFocus: (key: string) => void;
  report: Report;
}

/** Puts what was written back in New session's own box, ahead of anything written there since, for
 *  words that went off from it and didn't get there once it was put away. */
export function backToNewSession(written: string): void {
  restoreDraft(NEW_DRAFT, [written.trimEnd(), readDraft(NEW_DRAFT)].filter((t) => t.trim()).join('\n\n'));
}

export function useNewSession({ selectedKey, board, deviceLanes, reveal, setBoxFocus, report }: NewSessionInput) {
  const [newShown, setNewShown] = useState<NewSessionShown | null>(null);
  useEffect(() => setNewShown((n) => newSessionAfter(n, selectedKey)), [selectedKey]);
  const showStarted = useLatest(() => {
    const started = newShown?.started;
    if (!started) return;
    const lane = listedIn([...(board?.lanes ?? []), ...deviceLanes], started.key);
    if (lane) {
      setNewShown(null);
      reveal.current({ kind: 'session', laneId: lane.id, key: started.key });
      setBoxFocus(`${lane.id}::${started.key}`);
    } else if (Date.now() - started.at >= NEW_SESSION_WAIT_MS) {
      setNewShown(null);
      report.info(started.message ?? 'It started, and shows here once it’s listed.');
    }
  });
  useEffect(() => showStarted.current(), [board, deviceLanes, newShown, showStarted]);
  const shownNow = useLatest(newShown);
  /** Starts what the box of the new session `shown` is set to: what the start answers goes to that
   *  open alone. A failure is said in it, with what was written put back in its box; one that comes
   *  once you've gone on to something else is said in the window, and the words are New session's
   *  for when you're back. */
  const sendNew = async (shown: NewSessionShown, { spec, written }: SentStart) => {
    const mine = (change: (n: NewSessionShown) => NewSessionShown | null) => setNewShown((n) => forOpen(n, shown.opened, change));
    const at = Date.now();
    writeDraft(shown.kept, '');
    mine((n) => ({ ...n, sending: { written, account: spec.account, at }, error: null }));
    let started: Started | null;
    try {
      started = await startFromQuick(spec);
    } catch (e) {
      if (shownNow.current?.opened === shown.opened) {
        writeDraft(shown.kept, written);
        mine((n) => ({ ...n, sending: null, error: errorText(e) }));
      } else {
        if (written.trim()) backToNewSession(written);
        report.error(`${spec.account} didn’t start: ${errorText(e)}${written.trim() ? ' What you wrote is in New session.' : ''}`);
      }
      return;
    }
    // A harness that names its own sessions, or one that hasn't said yet, gives no key to wait
    // for: what the start said goes instead.
    const key = started?.key;
    if (!key) {
      mine(() => null);
      if (started?.message) report.info(started.message);
      return;
    }
    startedAhead(key, spec.prompt, at);
    const message = started?.message ?? null;
    mine((n) => ({ ...n, started: { key, at: Date.now(), message } }));
    window.setTimeout(() => showStarted.current(), NEW_SESSION_WAIT_MS + 100);
  };
  /** Keeps what the box of `shown` is set to, and why it couldn't start while it says so, for another
   *  view and back. */
  const keepNew = (shown: NewSessionShown, ask: NewSession, error: string | null) => setNewShown((n) => forOpen(n, shown.opened, (m) => ({ ...m, ask, error })));
  /** Shows New session on `ask` over the row `over`: to write its first prompt, or, sent on one in
   *  the quick panel already (`sent`), starting on it there and then. `from`: the view the window
   *  was on, which closing it goes back to. */
  const openNew = (on: NewSession, over: string | null, sent?: SentStart, from?: string) => {
    // One sent already goes back in a box of its own if it fails, not over what you'd written.
    const ask = sent ? { ...on, prompt: sent.written } : on;
    const kept = newSessionDraft(ask);
    const asked = newSessionDraft({ prompt: '' });
    // What was changed of a prompt that was for no todo is another prompt's now, or New session's
    // own once that has nothing written: a todo's stays the todo's.
    if (kept === asked) writeDraft(asked, '');
    else if (kept === NEW_DRAFT && !readDraft(NEW_DRAFT)) moveDraft(asked, NEW_DRAFT);
    // Opened again from its own box (a todo picked there), it goes back to where that did.
    const back = from === 'sessions' ? newShown?.from : from;
    const shown: NewSessionShown = { ask, kept, over, from: back, opened: Date.now(), sending: null, error: null, started: null };
    setNewShown(shown);
    if (sent) void sendNew(shown, sent);
  };
  return { newShown, setNewShown, sendNew, keepNew, openNew };
}
