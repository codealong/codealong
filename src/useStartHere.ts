// The ways to start something from the main window (App.tsx): New session, in its Sessions panel
// (useNewSession.ts), and the quick panel, which finds things too. Each in the project the window is
// on.

import { useCallback, type RefObject } from 'react';
import { showQuick, windowLabel, type Reveal } from './api';
import { shortOf } from './devices';
import { agentId } from './start';

/** What New session is asked for: where it starts, on which account, for which todos and on what
 *  prompt, as far as whoever asks says. */
export interface StartAsk {
  laneId: string | null;
  account?: string;
  todo?: string | null;
  todos?: string[];
  prompt?: string;
  project?: string;
}

/** A worktree as a start from here takes it: a new session starts on this device unless its box says
 *  otherwise, so one on another device's worktree starts without one. */
const here = (laneId: string | null) => (laneId && shortOf(laneId) ? null : laneId);

export function useStartHere(project: { readonly current: string }, reveal: RefObject<(r: Reveal) => void>) {
  // The panel tells this window how a start of its goes.
  const openQuick = useCallback((at: { laneId: string | null }) => void showQuick({ project: project.current, laneId: here(at.laneId), opener: windowLabel() }), [project]);
  const newSession = useCallback(
    ({ laneId, account, todo, todos, ...at }: StartAsk) =>
      reveal.current({ kind: 'new', ask: { project: project.current, ...at, laneId: here(laneId), agent: account ? agentId(account, null) : null, todos: todos ?? (todo ? [todo] : []) } }),
    [project, reveal],
  );
  return { openQuick, newSession };
}
