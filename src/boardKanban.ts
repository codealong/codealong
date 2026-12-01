// A board's Kanban and Canvas card rules: which todos and sessions a board shows, which column
// each lands in and in what order, which columns start folded as rails, and how the find and
// filters match cards on a canvas (tested in boardLists.test.ts).

import { columnsOf, inPrLoop, stageOfColumn, type BoardColumn, type BoardDoc, type Stage } from './boards/model';
import { columnOf, memberTest, ownLabels, sessionStage, subjectsOf, todoStage, type Subject } from './boards/rules';
import { refId, type Entities, type RefItem } from './canvas/model';
import { bySession, byStatusTime, listedStatus, narrowed, sessionHomes, snoozedApart, unattended, type Filter } from './lanes';
import { ALL_PROJECTS, inProject } from './quick';
import { itemSection, todoInFilter, todoItem, type TodoItem } from './todos';
import type { Board, Label, Lane, PrItem, Session, Todo } from './types';
import type { PrRowItem } from './ui/PrsView';
import type { SessionItem } from './ui/SessionsView';
import { archivedOn, laneInQuery, prInFilter, prInQuery, sessionInFilter, sessionInQuery, sessionItemsOf, shownSessionsOf, todoInQuery, unarchived, type FacetOption, type Facets, type Said } from './boardLists';

/** A card on a board's Kanban: a todo, with the sessions on it, or a session on no todo. */
export type KanbanCard = TodoItem | SessionItem;

/** The column the cards no column takes go in, shown only while it holds some. */
export const NO_COLUMN = '';

export interface KanbanColumn {
  id: string;
  label: string;
  /** The board's column, or null for the cards no column takes (`NO_COLUMN`). */
  column: BoardColumn | null;
  /** The one stage a stage column follows: its glyph, its words, and what a drop on it does. */
  stage: Stage | null;
  cards: KanbanCard[];
}

/** Whether a column shows open rather than as a rail: one that starts folded (Done) is a rail
 *  until it's opened (`opened`), and so is an empty one of the stages only a PR's facts fill
 *  (Validating, Ready to merge: nothing dropped there lands there), till a card comes or it's
 *  opened, so a board with a panel beside it still has room for In review. */
export function columnShown(c: Pick<KanbanColumn, 'column' | 'stage' | 'cards'>, opened: boolean): boolean {
  return opened || !columnFolds(c);
}

/** Whether a column is a rail unless it's opened (`columnShown`), which its Hide puts back. */
export function columnFolds(c: Pick<KanbanColumn, 'column' | 'stage' | 'cards'>): boolean {
  return !!c.column?.folded || (c.cards.length === 0 && (c.stage === 'validating' || c.stage === 'ready'));
}

/** How far back Done goes when the age filter says all: as far as sessions do. */
export const DONE_SPAN = 14 * 86_400_000;
const NO_PINS: Set<string> = new Set();

/** How a card's session stands in its column, as Sessions sorts by status: Needs you, Your turn,
 *  Working, then the rest; a snoozed one that isn't working waits with the rest, and one set aside
 *  for its side conversation is with what's working. */
function standing(s: Session | null): number {
  if (!s || snoozedApart(s)) return 3;
  return AGENT_RANK[listedStatus(s)] ?? 3;
}
const AGENT_RANK: Partial<Record<Session['status'], number>> = { needs: 0, error: 0, unread: 1, working: 2 };

/** The session a card goes by: a session's own, a todo's most urgent one. */
export function cardLead(c: KanbanCard): Session | null {
  if (c.kind === 'agent') return c.session;
  return c.sessions.map((p) => p.session).sort((a, b) => standing(a) - standing(b) || bySession(a, b))[0] ?? null;
}

/** By whose move it is, as Sessions sorts by status: what needs you, then your turns, then what's
 *  working, each the longest first, so what waits on you is a queue; then the rest, the one you
 *  last sent a prompt first (a todo with no session by when it last changed), so cards hold still
 *  while agents work. Ties keep the order they came in: todos in yours. */
export function byMove(cards: KanbanCard[]): KanbanCard[] {
  const leads = new Map(cards.map((c) => [c, cardLead(c)]));
  const at = (c: KanbanCard, s: Session | null) => s?.lastPromptAt ?? (c.kind === 'todo' ? c.todo.updatedAt : 0);
  return [...cards].sort((a, b) => {
    const [x, y] = [leads.get(a) ?? null, leads.get(b) ?? null];
    const [sx, sy] = [standing(x), standing(y)];
    if (sx !== sy) return sx - sy;
    return sx < 3 && x && y ? byStatusTime(x, y) : at(b, y) - at(a, x);
  });
}

/** When a card's work last moved on: a todo when it was marked done, else when it changed; a
 *  session when it last did something. */
function doneAt(c: KanbanCard): number {
  return c.kind === 'todo' ? (c.todo.doneAt ?? c.todo.updatedAt) : c.session.lastActivity;
}

/** The latest first. */
function byLatest(cards: KanbanCard[]): KanbanCard[] {
  return [...cards].sort((a, b) => doneAt(b) - doneAt(a) || a.key.localeCompare(b.key));
}

/** In your order: the board's for what it has placed, else the order they came in (todos in the
 *  Todo view's order); a todo that waits goes after the rest. */
function byHand(cards: KanbanCard[], order: readonly string[], todos: Todo[]): KanbanCard[] {
  const at = new Map(order.map((c, i) => [c, i]));
  const rank = (c: KanbanCard) => at.get(c.kind === 'todo' ? `todo:${c.todo.id}` : `session:${c.session.key}`) ?? Infinity;
  const waits = (c: KanbanCard) => (c.kind === 'todo' && itemSection(c, todos) === 'waiting' ? 1 : 0);
  return [...cards].sort((a, b) => waits(a) - waits(b) || rank(a) - rank(b));
}

/** A session worth a card of its own: running, or waiting on you, as a card lists a todo's
 *  sessions (card/data.ts). One that ended and that you've seen has gone on, unless its PR is
 *  still in review; a todo it's on keeps it on that todo's card. */
function current(s: Session): boolean {
  return s.live || (s.status !== 'idle' && s.status !== 'stopped');
}

export interface KanbanInput {
  /** The todos listed (the search and filters applied), in your order. */
  todoRows: TodoItem[];
  todos: Todo[];
  /** The sessions listed, the same, with the archived ones the board has by hand (`archivedOn`). */
  sessions: SessionItem[];
  prs: PrItem[];
  /** Done todos go back to here, but those the board has by hand. */
  doneSince: number;
  board: BoardDoc;
  /** What the board's rules ask of each thing in the project (boards/rules.ts `subjectsOf`). */
  subjects: Map<string, Subject>;
  /** Whether a card is on the board (boards/rules.ts `memberTest`). */
  member: (card: string) => boolean;
  now: number;
}

/**
 * A board's Kanban: its columns (the stages, unless it has its own), each always there, and No
 * column after them while some card goes in none. The cards are the board's todos among those
 * listed, and its sessions among those listed that aren't on an open todo's card, which shows
 * them: each one put on the board by hand, and the rest that are worth one (`current`, or with
 * its PR open and not a draft: boards/model.ts `inPrLoop`), but helpers and headless runs that don't need you (lanes.ts `unattended`), which work
 * for another session. A session is the board's when it is, or its worktree is, or a PR it worked
 * on. Done todos go back to `doneSince`, but those put on the board by hand; archived ones are on
 * no board. Each column goes in its own order: yours, whose move it is, or the latest first.
 */
export function kanbanColumns({ todoRows, todos, sessions, prs, doneSince, board, subjects, member, now }: KanbanInput): KanbanColumn[] {
  const columns = columnsOf(board);
  const { todoCards, sessionCards } = boardCards({ todoRows, todos, sessions, prs, doneSince, board, member }, false);
  const into = new Map<string, KanbanCard[]>(columns.map((c) => [c.id, []]));
  const loose: KanbanCard[] = [];
  for (const c of [...todoCards, ...sessionCards]) {
    const subject = subjects.get(c.kind === 'todo' ? `todo:${c.todo.id}` : `session:${c.session.key}`);
    const col = subject ? columnOf(subject, columns, board.placed, now) : null;
    (col != null ? (into.get(col) ?? loose) : loose).push(c);
  }
  const order = board.order ?? [];
  const sorted = (c: BoardColumn, cards: KanbanCard[]) => (c.sort === 'hand' ? byHand(cards, order, todos) : c.sort === 'move' ? byMove(cards) : byLatest(cards));
  const out: KanbanColumn[] = columns.map((c) => ({ id: c.id, label: c.name, column: c, stage: stageOfColumn(c), cards: sorted(c, into.get(c.id) ?? []) }));
  if (loose.length > 0) out.push({ id: NO_COLUMN, label: 'No column', column: null, stage: null, cards: byMove(loose) });
  return out;
}

/** The sessions among `sessions` that a board's Kanban shows as cards of their own
 *  (`kanbanColumns`). */
export function kanbanSessionCards(input: Omit<KanbanInput, 'subjects' | 'now'>): SessionItem[] {
  return boardCards(input, false).sessionCards;
}

/** A board's todos among `todoRows` and its sessions among `sessions`, as `kanbanColumns` says,
 *  but `withTodos`: then the sessions an open todo's card lists, which the board has with the
 *  todo, are cards of their own too. */
function boardCards({ todoRows, todos, sessions, prs, doneSince, board, member }: Omit<KanbanInput, 'subjects' | 'now'>, withTodos: boolean): { todoCards: TodoItem[]; sessionCards: SessionItem[] } {
  const added = new Set(board.added);
  const removed = new Set(board.removed);
  const todoCards = todoRows.filter((r) => {
    const card = `todo:${r.todo.id}`;
    return !r.todo.archivedAt && member(card) && (added.has(card) || !(todoStage(r, todos) === 'done' && doneAt(r) < doneSince));
  });
  // What an open todo's card lists, which has no archived session: one of those goes on a card of its own.
  const onCards = new Set(todoCards.filter((c) => todoStage(c, todos) !== 'done').flatMap((c) => c.sessions.map((p) => p.session.key)));
  const viaPrs = new Set(prs.filter((p) => member(`pr:${p.key}`)).flatMap((p) => p.sessions.map((s) => s.key)));
  const sessionCards = sessions.filter((r) => {
    const card = `session:${r.session.key}`;
    // Taken off the board, it stays off, though its worktree, a PR or a todo of its is on it.
    if (removed.has(card)) return false;
    const onTodo = onCards.has(r.session.key);
    if (onTodo ? !withTodos : !(member(card) || member(`worktree:${r.lane.id}`) || viaPrs.has(r.session.key))) return false;
    return added.has(card) || (!unattended(r.session) && (current(r.session) || inPrLoop(sessionStage(r, prs))));
  });
  return { todoCards, sessionCards };
}

export interface CanvasInput {
  /** Every todo in the board's project, with none of a window's search or filters. */
  todoItems: TodoItem[];
  todos: Todo[];
  /** Every session in it, with the archived ones the board has by hand (`archivedOn`). */
  sessions: SessionItem[];
  prs: PrItem[];
  board: BoardDoc;
  member: (card: string) => boolean;
}

/**
 * What a board's canvas shows by itself, by card id (canvas/model.ts `OnBoard`), whatever a
 * window's search, filters and age: the todos and sessions its Kanban shows but its done todos,
 * which the Kanban folds away in Done, and with every session an open todo's card lists that's
 * worth a card of its own, since the canvas puts each under its worktree; the open PRs it holds;
 * and whatever was put on it by hand. The worktrees it holds come on to head these (canvas/model.ts
 * `shownRefs`).
 */
export function canvasCards({ todoItems, todos, sessions, prs, board, member }: CanvasInput): Set<string> {
  const { todoCards, sessionCards } = boardCards({ todoRows: todoItems, todos, sessions, prs, doneSince: Infinity, board, member }, true);
  const added = new Set(board.added);
  const open = prs.filter((p) => member(`pr:${p.key}`) && (added.has(`pr:${p.key}`) || (p.state !== 'merged' && p.state !== 'closed')));
  return new Set([
    ...todoCards.map((r) => `todo:${r.todo.id}`),
    ...sessionCards.map((r) => `session:${r.session.key}`),
    ...open.map((p) => `pr:${p.key}`),
    ...board.added.filter((c) => c.startsWith('worktree:') && member(c)),
  ]);
}

/** A canvas's labels, in your labels' order, each counting the cards on the canvas that match
 *  the find and status filter and wear it (by their board subjects, `boards/rules.ts`), so a
 *  pick's count is how many cards it lights up. One picked that's since been deleted is still
 *  offered, so it can be unpicked. */
export function canvasLabelOptions(cards: readonly Pick<RefItem, 'ref' | 'key'>[], labels: Label[], f: Facets, subjects: ReadonlyMap<string, Pick<Subject, 'labels'>>, matches: (it: Pick<RefItem, 'ref' | 'key'>) => boolean): FacetOption[] {
  const counts = new Map<string, number>();
  for (const it of cards) {
    if (!matches(it)) continue;
    const s = subjects.get(refId(it.ref, it.key));
    for (const id of new Set(s?.labels ?? [])) counts.set(id, (counts.get(id) ?? 0) + 1);
  }
  const known = labels.filter((l) => counts.has(l.id) || f.labels?.includes(l.id)).map((l) => ({ id: l.id, label: l.name, count: counts.get(l.id) ?? 0, color: l.color }));
  const gone = (f.labels ?? []).filter((id) => !labels.some((l) => l.id === id)).map((id) => ({ id, label: 'Deleted label', count: 0 }));
  return [...known, ...gone];
}

/** Whether a card on the canvas matches the list's find, the status filter and any labels picked,
 *  as its row would in its own view (and by its board subject's labels, `boards/rules.ts`, with
 *  a fallback to a card's own labels if it isn't in `subjects`). */
export function cardMatches(it: Pick<RefItem, 'ref' | 'key'>, e: Entities, todoItems: TodoItem[], prRowOf: (pr: PrItem) => PrRowItem, query: string, said: Said, filter: readonly Filter[], since: string, labelIds: readonly string[] = [], subjects?: ReadonlyMap<string, Pick<Subject, 'labels'>>, labels: readonly Label[] = []): boolean {
  const base = (): boolean => {
    switch (it.ref) {
      case 'worktree': {
        const lane = e.lanes.get(it.key);
        return !!lane && laneInQuery(lane, query, said) && !!narrowed(lane, filter, since);
      }
      case 'session': {
        const p = e.sessions.get(it.key);
        const row: SessionItem | null = p ? { kind: 'agent', key: it.key, lane: p.lane, session: p.session } : null;
        return !!row && sessionInQuery(row, query, said) && sessionInFilter(row, filter);
      }
      case 'todo': {
        const r = todoItems.find((x) => x.todo.id === it.key);
        return !!r && todoInQuery(r, query, said) && todoInFilter(r, filter);
      }
      case 'pr': {
        const pr = e.prs.get(it.key);
        const row = pr && prRowOf(pr);
        return !!row && prInQuery(row, query, said) && prInFilter(row, filter);
      }
    }
  };
  if (!base()) return false;
  if (labelIds.length === 0) return true;
  const s = subjects?.get(refId(it.ref, it.key));
  const has = s
    ? s.labels
    : it.ref === 'todo'
      ? (todoItems.find((x) => x.todo.id === it.key)?.todo.labels ?? [])
      : it.ref === 'session'
        ? ownLabels(e.sessions.get(it.key)?.session ?? {}, labels)
        : [];
  return has.some((id) => labelIds.includes(id));
}

/** A board's Kanban as `codealong board show` and `move` see it (boards/useBoardAsks.ts): from
 *  everything in its project on `lanes` (every worktree, archived sessions and all), with none of
 *  a window's search or filters, and what its canvas shows (`canvasCards`). Archived sessions are
 *  left out but the board's own (`archivedOn`), which it gives back for its canvas. */
export function kanbanOf(board: Board, rawLanes: Lane[], doc: BoardDoc, now: number) {
  const project = doc.project;
  const lanes = unarchived(rawLanes);
  const projectLanes = lanes.filter((l) => inProject(l, project));
  const archived = archivedOn(rawLanes, doc);
  const sessionItems = [...sessionItemsOf(projectLanes), ...archived];
  const laneById = new Map(lanes.map((l) => [l.id, l]));
  const labelById = new Map(board.labels.map((l) => [l.id, l]));
  const homes = sessionHomes(lanes);
  const todoItems = board.todos.filter((t) => project === ALL_PROJECTS || t.project === project).map((t) => todoItem(t, laneById, homes, labelById));
  const prs = board.prs.filter((p) => project === ALL_PROJECTS || p.project === project);
  const subjects = subjectsOf({ todoItems, todos: board.todos, sessionItems, lanes: projectLanes, prs, labels: board.labels });
  const member = memberTest(doc, subjects, now);
  const sessions = shownSessionsOf(sessionItems, 0, NO_PINS, '', []);
  const columns = kanbanColumns({ todoRows: todoItems, todos: board.todos, sessions, prs: board.prs, doneSince: now - DONE_SPAN, board: doc, subjects, member, now });
  const shows = canvasCards({ todoItems, todos: board.todos, sessions: sessionItems, prs, board: doc, member });
  return { columns, subjects, member, shows, archived };
}
