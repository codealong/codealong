// What a session's header shows besides the session itself (SessionHeader.tsx), looked up from
// the board: the PRs it worked on, the todos it's on, the session it came from with the ones
// that came of it, its headless runs, its side conversations and the starts it asked for that
// have no session yet, and the schedule it came from. The main window has indexes of its own for these; the windows that show one
// session at a time (the bar's peek, the waiting window) look them up here.

import { sessionHomes, sessionPrs } from './lanes';
import { lineageOf, type Lineage } from './lineage';
import { scheduleBySession } from './schedules';
import type { Board, Lane, Pr, Session, Todo } from './types';
import type { PrSessionsElsewhere } from './boardLists';

export interface SessionContext {
  prs: Pr[];
  todos: Todo[];
  lineage: Lineage;
  schedule: { id: string; name: string } | null;
}

/** Without a board yet, what the session's own worktree says: its PR, when the session is on its
 *  branch. `elsewhere` as lanes.ts `sessionPrs` has it, for a session on another of your Macs. */
export function sessionContext(board: Pick<Board, 'prs' | 'lanes' | 'todos' | 'sides' | 'starting' | 'schedules'> | null | undefined, lane: Lane, session: Session, elsewhere?: PrSessionsElsewhere): SessionContext {
  // Archived sessions are off the lists, so they aren't named as kin either.
  const homes = new Map([...sessionHomes(board?.lanes ?? [])].filter(([, p]) => !p.session.archived));
  return {
    prs: sessionPrs(board?.prs ?? [], lane, session, elsewhere),
    todos: (board?.todos ?? []).filter((t) => t.sessions.includes(session.key)),
    lineage: lineageOf(session, homes, board),
    schedule: scheduleBySession(board?.schedules).get(session.key) ?? null,
  };
}
