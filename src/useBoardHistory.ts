// Hook wiring Back/Forward history across Sessions and Boards (history.ts, boardHistory.ts):
// remembers per-board Kanban non-agent selections and tracks pending non-agent restoration across
// board switches and reloads so returning to a non-session Kanban stop never jumps to an agent row.

import { useEffect, useRef } from 'react';
import type { BoardDoc } from './boards/model';
import { currentHistoryStop, historyStopOk, historyStopTitle, resolveKanbanNonAgent, travelToStop } from './boardHistory';
import type { SelectionBatch } from './canvas/selection';
import { useSessionHistory, type HistoryBoardLayout } from './history';
import type { Placed } from './lanes';
import { useLatest } from './latest';
import type { View } from './mainViews';
import type { CanvasMode } from './ui/CanvasHost';
import type { SessionItem } from './ui/SessionsView';
import { backToConversation } from './botConversation';

export interface BoardHistoryArgs {
  storageKey: string;
  view: View;
  shownBoard: BoardDoc | null;
  boardBarLayout: HistoryBoardLayout;
  shownSession: string | null;
  selected: { kind: string; key: string } | null;
  selectedKey: string | null;
  pendingKanbanNonAgent: string | null;
  setPendingKanbanNonAgent: (boardId: string | null) => void;
  kanbanVisible: readonly { kind: string; key: string }[];
  boardsOn: boolean;
  allBoards: readonly BoardDoc[];
  current: string;
  cutoff: number;
  pinnedKeys: ReadonlySet<string>;
  showArchived: boolean;
  activeSessions: readonly SessionItem[];
  archivedItems: readonly SessionItem[];
  homeOf: (key: string) => Placed | undefined;
  pickProject: (project: string) => void;
  pickBoard: (id: string, inProject?: string) => void;
  setView: (view: View) => void;
  setCanvasMode: (mode: CanvasMode) => void;
  setSelectedKey: (key: string | null) => void;
  clearDrill: () => void;
  setCanvasSelection: (batch: SelectionBatch) => void;
  focusCanvas: (id: string) => void;
  clearCanvasSelection: () => void;
  unfoldSessionRow: (rowKey: string) => void;
  revealSession: (laneId: string, key: string) => void;
  sayQueue: (msg: null) => void;
  setBoxFocus: (key: string) => void;
}

export function useBoardHistory(args: BoardHistoryArgs) {
  const { view, shownBoard, selected, selectedKey, pendingKanbanNonAgent, setPendingKanbanNonAgent, kanbanVisible, allBoards, homeOf, storageKey } = args;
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

  const stop = currentHistoryStop(view, shownBoard, args.boardBarLayout, args.shownSession);
  const history = useSessionHistory(
    stop,
    (raw) => historyStopOk(raw, { boardsOn: args.boardsOn, boards: allBoards, current: args.current, cutoff: args.cutoff, pinnedKeys: args.pinnedKeys, homeOf }),
    storageKey,
  );
  const travel = useLatest((dir: 'back' | 'forward', box: boolean) => {
    // From a bot's session's record, back is to its conversation first, where the record was
    // opened from (botConversation.ts).
    if (dir === 'back' && backToConversation(args.shownSession)) return;
    const raw = dir === 'back' ? history.goBack() : history.goForward();
    travelToStop(raw, box, {
      boards: allBoards,
      current: args.current,
      showArchived: args.showArchived,
      activeSessions: args.activeSessions,
      archivedItems: args.archivedItems,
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
      revealSession: args.revealSession,
      sayQueue: args.sayQueue,
      setBoxFocus: args.setBoxFocus,
    });
  });
  const historyTitle = (to: string | null, word: string, none: string, keys: string) =>
    historyStopTitle(to, word, none, keys, { boards: allBoards, sessionTitle: (k) => homeOf(k)?.session.title ?? null });

  return { history, travel, historyTitle };
}
