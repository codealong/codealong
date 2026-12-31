// New session as the main window keeps it (App.tsx; newSession.ts has the rules): Sessions' panel
// shows it in place of the selected row's until another row is picked, and once sent, until the board
// lists the session it started, which then takes its place with the cursor in its box. One the quick
// panel sent already starts as it opens.

import { useEffect, useState } from 'react';
import { startedAhead } from './ahead';
import { startFromQuick, type Reveal } from './api';
import { readDraft, writeDraft } from './drafts';
import { useLatest } from './latest';
import { forOpen, listedIn, NEW_SESSION_WAIT_MS, newSessionAfter, newSessionDraft, type NewSession, type NewSessionShown, type SentStart } from './newSession';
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
  /** Starts what the box of the new session `shown` is set to: what the start answers goes to that
   *  open alone. A failure is said in it, with what was written put back in its box, unless something
   *  newer was written there meanwhile. */
  const sendNew = async (shown: NewSessionShown, { spec, written }: SentStart) => {
    const mine = (change: (n: NewSessionShown) => NewSessionShown | null) => setNewShown((n) => forOpen(n, shown.opened, change));
    const at = Date.now();
    const kept = newSessionDraft(shown.ask);
    writeDraft(kept, '');
    mine((n) => ({ ...n, sending: { written, account: spec.account, at }, error: null }));
    let started: Started | null;
    try {
      started = await startFromQuick(spec);
    } catch (e) {
      if (!readDraft(kept)) writeDraft(kept, written);
      mine((n) => ({ ...n, sending: null, error: errorText(e) }));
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
  /** Keeps what the box of `shown` is set to, for another view and back. */
  const keepNew = (shown: NewSessionShown, ask: NewSession) => setNewShown((n) => forOpen(n, shown.opened, (m) => ({ ...m, ask })));
  /** Shows New session on `ask` over the row `over`: to write its first prompt, or, sent on one in
   *  the quick panel already (`sent`), starting on it there and then. `from`: the view the window
   *  was on, which closing it goes back to. */
  const openNew = (on: NewSession, over: string | null, sent?: SentStart, from?: string) => {
    // One sent already goes back in a box of its own if it fails, not over what you'd written.
    const ask = sent ? { ...on, prompt: sent.written } : on;
    const shown: NewSessionShown = { ask, over, from: from === 'sessions' ? undefined : from, opened: Date.now(), sending: null, error: null, started: null };
    // What it opens on is its box's from here, as anything written there is.
    if (ask.prompt !== undefined) writeDraft(newSessionDraft(ask), ask.prompt);
    setNewShown(shown);
    if (sent) void sendNew(shown, sent);
  };
  return { newShown, setNewShown, sendNew, keepNew, openNew };
}
