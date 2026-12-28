// Hook wiring Back/Forward history across the main window (history.ts, boardHistory.ts):
// remembers per-board Kanban non-agent selections and tracks pending non-agent restoration across
// board switches and reloads so returning to a non-session Kanban stop never jumps to an agent row.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { Reveal } from './api';
import type { DashboardsHandle } from './dashboards/useDashboards';
import { middleTruncate } from './format';
import type { ListRow } from './boardLists';
import { homeOf as findSession, type Placed } from './lanes';
import { VIEWS, type View } from './mainViews';
import { ALL_PROJECTS, inProject } from './quick';
import { todoRowKey } from './queue';
import type { Board, ProjectSummary, Todo } from './types';
import type { QueueNavigation, WaitingHandle } from './ui/WaitingWork';
import type { useSchedulesView } from './useSchedulesView';
import type { BoardDoc } from './boards/model';
import { currentHistoryStop, historyStopOk, historyStopTitle, resolveKanbanNonAgent, travelToStop } from './boardHistory';
import type { SelectionBatch } from './canvas/selection';
import { pageHistoryStop, parseHistoryStop, useHistoryNavigation, useHistoryStore, type HistoryBoardLayout, type PageStop } from './history';
import { useLatest } from './latest';
import type { CanvasMode } from './ui/CanvasHost';
import type { SessionItem } from './ui/SessionsView';
import { backToConversation } from './botConversation';

export interface BoardHistoryArgs {
  store: ReturnType<typeof useHistoryStore>;
  waitingBoard: Board | null;
  projects: readonly ProjectSummary[];
  todos: readonly Todo[];
  schedules: ReturnType<typeof useSchedulesView>;
  dashboards: DashboardsHandle;
  reveal: (r: Reveal) => void;
  view: View;
  shownBoard: BoardDoc | null;
  boardBarLayout: HistoryBoardLayout;
  shownSession: string | null;
  selected: ListRow | null;
  visible: readonly ListRow[];
  selectedKey: string | null;
  pendingKanbanNonAgent: string | null;
  setPendingKanbanNonAgent: (boardId: string | null) => void;
  kanbanVisible: readonly { kind: string; key: string }[];
  boardsOn: boolean;
  allBoards: readonly BoardDoc[];
  current: string;
  cutoff: number;
  pinnedKeys: ReadonlySet<string>;
  activeSessions: readonly SessionItem[];
  archivedListed: readonly SessionItem[];
  homeOf: (key: string) => Placed | undefined;
  pickProject: (project: string) => void;
  setProject: (project: string) => void;
  pickBoard: (id: string, inProject?: string) => void;
  setView: (view: View) => void;
  setCanvasMode: (mode: CanvasMode) => void;
  setSelectedKey: (key: string | null) => void;
  clearDrill: () => void;
  setCanvasSelection: (batch: SelectionBatch) => void;
  focusCanvas: (id: string) => void;
  clearCanvasSelection: () => void;
  unfoldSessionRow: (rowKey: string) => void;
  sayQueue: (msg: null) => void;
  setBoxFocus: (key: string) => void;
}

/** The live board drops archived sessions. Ask for just the missing ones from history along
 *  with the other panels' archived sessions, so Back still works after Mark as done. */
export function useMainHistory(storageKey: string) {
  const store = useHistoryStore(storageKey);
  const keys = store[0].keys;
  const sessions = useMemo(() => keys.flatMap((raw) => {
    const stop = parseHistoryStop(raw);
    const session = stop.kind === 'session' ? stop.key : stop.sessionKey;
    return session ? [session] : [];
  }), [keys]);
  return { store, sessions };
}

function currentStop(a: BoardHistoryArgs, card: PageStop | null) {
  const { view, selected, current, shownSession } = a;
  switch (view) {
    case 'queue':
      return card && pageHistoryStop(view, current, card.key, card.sessionKey);
    case 'prs':
      return selected?.kind === 'pr' ? pageHistoryStop(view, current, selected.pr.key) : null;
    case 'todo':
      return selected?.kind === 'todo' ? pageHistoryStop(view, current, selected.key) : null;
    case 'schedules':
      return a.schedules.selectedSchedule ? pageHistoryStop(view, current, a.schedules.selectedSchedule.id, shownSession) : shownSession;
    case 'dashboards':
      return a.dashboards.shownId && pageHistoryStop(view, current, a.dashboards.shownId);
    case 'team':
      return pageHistoryStop(view, current, null);
    default:
      return currentHistoryStop(view, a.shownBoard, a.boardBarLayout, shownSession);
  }
}

/** Use the board the card reads, not just the rows still waiting. A reply, snooze or review
 *  can take a row out of the list before you go back. A missing item is skipped. */
function pageTitleOf(p: PageStop, a: BoardHistoryArgs): string | null {
  const { key, project, view, sessionKey } = p;
  const board = a.waitingBoard;
  if (!board || (project !== ALL_PROJECTS && !a.projects.some((x) => x.name === project))) return null;
  const label = VIEWS.find((v) => v.id === view)!.label;
  const title = (s: string) => `${middleTruncate(s, 44)} · ${label}`;
  if (view === 'team') return project === 'Elsewhere' ? null : title(project);
  if (view === 'dashboards') {
    if (!board.experimental?.dashboards) return null;
    const dash = a.dashboards.listed.find((d) => d.id === key);
    return dash ? title(dash.name) : project !== a.current && key ? title(project) : null;
  }
  if (view === 'schedules') {
    const schedule = board.schedules?.find((s) => s.id === key);
    if (!schedule) return null;
    return sessionKey ? title(a.homeOf(sessionKey)?.session.title ?? schedule.name) : title(schedule.name);
  }
  if (view === 'queue' && sessionKey) {
    const known = a.homeOf(sessionKey);
    const home = known && (!known.lane.device || known.session.archived) ? known : findSession(board.lanes, sessionKey);
    return home && (!home.lane.hidden || inProject(home.lane, project)) ? title(home.session.title) : null;
  }
  if (!key) return null;
  if (view === 'todo' || key.startsWith('todo:')) {
    const todo = a.todos.find((t) => todoRowKey(t.id) === key);
    return todo ? title(todo.title || 'Untitled todo') : null;
  }
  const pr = board.prs.find((r) => r.key === key);
  return pr ? title(`#${pr.number} ${pr.title}`) : null;
}

/** Reopen a page in the project where it was visited. A mounted Queue can revisit the
 *  card in place, keeping track of what's been handled. */
function restorePage(p: PageStop, args: BoardHistoryArgs, queue: WaitingHandle | null, setCard: (card: PageStop) => void) {
  const { current, view } = args;
  const { project, key, sessionKey } = p;
  if (key && (p.view === 'prs' || p.view === 'todo' || p.view === 'schedules')) {
    // A row that's already in sight needs no reveal, which would clear a search or filter.
    const row = p.view === 'prs' ? `pr:${key}` : key;
    if (view === p.view && project === current && args.visible.some((r) => r.key === row)) {
      args.setSelectedKey(row);
      return;
    }
    if (p.view === 'prs') args.reveal({ kind: 'pr', key });
    else if (p.view === 'todo') args.reveal({ kind: 'todo', id: key.slice('todo:'.length) });
    else {
      args.reveal({ kind: 'schedule', id: key });
      args.schedules.setScheduleSession(sessionKey);
    }
    // Reveal can choose the item's home. Restore the scope it was visited in (including
    // All projects) without clearing the selection we just made.
    if (project !== current) args.setProject(project);
    return;
  }
  if (project !== current) args.pickProject(project);
  if (p.view === 'queue') {
    setCard(p);
    const to = sessionKey ?? key;
    if (project === current && to) queue?.revisit(to);
  } else if (p.view === 'dashboards' && key) args.dashboards.pick(key, project);
  args.setView(p.view);
}

export function useBoardHistory(args: BoardHistoryArgs) {
  const { view, shownBoard, selected, selectedKey, pendingKanbanNonAgent, setPendingKanbanNonAgent, kanbanVisible, allBoards, homeOf, current } = args;
  const lastKanbanTodo = useRef<Map<string, string>>(new Map());
  if (view === 'kanban' && shownBoard && selected?.kind === 'todo') {
    lastKanbanTodo.current.set(shownBoard.id, selected.key);
  }
  useEffect(() => {
    if (!pendingKanbanNonAgent) return;
    if (view !== 'kanban' || (shownBoard?.id === pendingKanbanNonAgent && selectedKey !== null)) {
      setPendingKanbanNonAgent(null);
    }
  }, [pendingKanbanNonAgent, setPendingKanbanNonAgent, view, shownBoard?.id, selectedKey]);

  const queue = useRef<WaitingHandle>(null);
  const [card, setCard] = useState<PageStop | null>(null);
  // A regular visit starts at the first item. Only history asks for a specific card on mount.
  if (card && (view !== 'queue' || card.project !== current)) setCard(null);
  const onShown = useCallback((key: string | null, session: boolean) => {
    setCard(key ? { kind: 'page', view: 'queue', project: current, key: session ? null : key, sessionKey: session ? key : null } : null);
  }, [current]);
  const pageTitle = (p: PageStop) => pageTitleOf(p, args);
  const stop = currentStop(args, card);
  const history = useHistoryNavigation(
    stop,
    (raw) => historyStopOk(raw, { pageTitle, boardsOn: args.boardsOn, boards: allBoards, current: args.current, cutoff: args.cutoff, pinnedKeys: args.pinnedKeys, homeOf }),
    args.store,
  );
  const archived = card?.sessionKey ? homeOf(card.sessionKey) : undefined;
  const navigation: QueueNavigation = {
    handle: queue, initialKey: card?.sessionKey ?? card?.key ?? null, onShown, remember: history.remember,
    archived: archived?.session.archived ? archived : undefined,
  };
  const travel = useLatest((dir: 'back' | 'forward', box: boolean) => {
    // From a bot's session's record, back is to its conversation first, where the record was
    // opened from (botConversation.ts).
    if (dir === 'back' && backToConversation(view === 'queue' ? card?.sessionKey ?? null : args.shownSession)) return;
    const raw = dir === 'back' ? history.goBack() : history.goForward();
    travelToStop(raw, box, {
      showPage: (p) => restorePage(p, args, queue.current, setCard),
      boards: allBoards,
      current: args.current,
      activeSessions: args.activeSessions,
      archivedListed: args.archivedListed,
      homeOf,
      pickProject: args.pickProject,
      pickBoard: args.pickBoard,
      setView: args.setView,
      setCanvasMode: args.setCanvasMode,
      setSelectedKey: args.setSelectedKey,
      kanbanNonAgentKey: (id) => resolveKanbanNonAgent(id, shownBoard?.id, lastKanbanTodo.current, kanbanVisible),
      setPendingKanbanNonAgent,
      clearDrill: args.clearDrill,
      setCanvasSelection: args.setCanvasSelection,
      focusCanvas: args.focusCanvas,
      clearCanvasSelection: args.clearCanvasSelection,
      unfoldSessionRow: args.unfoldSessionRow,
      revealSession: (laneId, key) => args.reveal({ kind: 'session', laneId, key }),
      sayQueue: args.sayQueue,
      setBoxFocus: args.setBoxFocus,
    });
  });
  const historyTitle = (to: string | null, word: string, none: string, keys: string) =>
    historyStopTitle(to, word, none, keys, { boards: allBoards, pageTitle, sessionTitle: (k) => homeOf(k)?.session.title ?? null });

  return { history, travel, historyTitle, navigation };
}
