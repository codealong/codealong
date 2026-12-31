// The todos a new session is for, as its box says them (ui/QuickBits.tsx `TodoStrip`): what they wait
// on, who's on them already, and which are marked as waiting. Kept free of React.

import { sessionHomes } from './lanes';
import { blockedBy, todoItem } from './todos';
import type { Board, Lane, Session, Todo } from './types';

export interface StartTodos {
  /** Them, in the order they were picked, and the first, whose prompt a start on one goes on. */
  forTodos: Todo[];
  todo: Todo | null;
  /** The ones that wait on a todo that isn't done and isn't among them, with those, and all they
   *  wait on, each once. */
  blocked: { t: Todo; on: Todo[] }[];
  waitsOn: Todo[];
  /** The ones marked as waiting. */
  marked: Todo[];
  /** The ones whose primary session is running, with it. */
  held: { todo: Todo; at: { lane: Lane; session: Session } }[];
}

export function startTodosOf(board: Board | null, ids: readonly string[]): StartTodos {
  if (!board || ids.length === 0) return { forTodos: [], todo: null, blocked: [], waitsOn: [], marked: [], held: [] };
  const forTodos = ids.flatMap((id) => board.todos.find((t) => t.id === id) ?? []);
  const blocked = forTodos.map((t) => ({ t, on: blockedBy(t, board.todos).filter((w) => !ids.includes(w.id)) })).filter((b) => b.on.length > 0);
  const laneById = new Map(board.lanes.map((l) => [l.id, l]));
  const homes = sessionHomes(board.lanes);
  return {
    forTodos,
    todo: forTodos[0] ?? null,
    blocked,
    waitsOn: [...new Map(blocked.flatMap((b) => b.on).map((w) => [w.id, w])).values()],
    marked: forTodos.filter((t) => t.waiting),
    held: forTodos.flatMap((t) => {
      const at = todoItem(t, laneById, homes, new Map()).primary;
      return at ? [{ todo: t, at }] : [];
    }),
  };
}
