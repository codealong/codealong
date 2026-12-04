// A live section (the engine's `Content::Live`): the sessions on one of the project's boards, worked
// out here as the board's Kanban works out what it holds (boards/rules.ts `memberTest`), the work
// that moved on latest first. A board the dashboard names that isn't there says so in the section.

import type { BoardDoc } from '../boards/model';
import { memberTest, type Subject } from '../boards/rules';
import type { Placed } from '../lanes';
import { inProject } from '../quick';
import { durationMs } from './model';

/** How many sessions a live section shows. */
export const LIVE_MOST = 12;

/** The board a live section names: by its id, else by its name, the dashboard's project's first. */
export function boardNamed(boards: readonly BoardDoc[], name: string, project: string): BoardDoc | null {
  const n = name.trim().toLowerCase();
  const named = boards.filter((b) => b.id === name.trim() || b.name.toLowerCase() === n);
  return named.find((b) => b.id === name.trim()) ?? named.find((b) => b.project === project) ?? named[0] ?? null;
}

/** The sessions a board holds, whose work moved on within `since` (all of them without it), the
 *  latest first, at most `most`; and how many more there are. A board shows its own project's
 *  work alone, as its Kanban does, though the window shows every project's. */
export function liveSessions(board: BoardDoc, subjects: ReadonlyMap<string, Subject>, homes: ReadonlyMap<string, Placed>, now: number, since: string | null, most = LIVE_MOST): { rows: Placed[]; more: number } {
  const member = memberTest(board, subjects as Map<string, Subject>, now);
  const within = since ? durationMs(since) : null;
  const on = [...subjects.values()]
    .filter((s) => s.ref === 'session' && member(s.card) && (within === null || s.activity >= now - within))
    .sort((a, b) => b.activity - a.activity)
    .flatMap((s) => homes.get(s.card.slice('session:'.length)) ?? [])
    .filter((r) => inProject(r.lane, board.project));
  return { rows: on.slice(0, most), more: Math.max(0, on.length - most) };
}
