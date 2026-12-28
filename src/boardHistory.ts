// Back/forward history stops across the main window’s views (history.ts, App.tsx): computes the
// current stop, checks whether a stored stop is still reachable, formats the title-bar tooltips,
// and restores the selected item in its original view.

import type { BoardDoc } from './boards/model';
import { refId } from './canvas/model';
import type { SelectionBatch } from './canvas/selection';
import { middleTruncate } from './format';
import { boardHistoryStop, parseHistoryStop, type HistoryBoardLayout, type PageStop } from './history';
import type { Placed } from './lanes';
import type { View } from './mainViews';
import { ALL_PROJECTS, inProject } from './quick';
import type { CanvasMode } from './ui/CanvasHost';
import type { SessionItem } from './ui/SessionsView';

/** The current navigation stop for Back/Forward history. */
export function currentHistoryStop(
  view: View,
  shownBoard: BoardDoc | null,
  boardBarLayout: HistoryBoardLayout,
  shownSession: string | null,
): string | null {
  if ((view === 'canvas' || view === 'kanban') && shownBoard) {
    return boardHistoryStop(shownBoard.id, view === 'kanban' ? 'kanban' : boardBarLayout, shownSession);
  }
  return shownSession;
}

export interface HistoryOkContext {
  pageTitle?: (stop: PageStop) => string | null;
  boardsOn: boolean;
  boards: readonly BoardDoc[];
  current: string;
  cutoff: number;
  pinnedKeys: ReadonlySet<string>;
  homeOf: (key: string) => Placed | undefined;
}

/** Whether a stored stop can still be visited (deleted boards and hidden/expired sessions are skipped). */
export function historyStopOk(raw: string, ctx: HistoryOkContext): boolean {
  const stop = parseHistoryStop(raw);
  if (stop.kind === 'page') return ctx.pageTitle?.(stop) != null;
  if (stop.kind === 'board') {
    return ctx.boardsOn && ctx.boards.some((b) => b.id === stop.boardId);
  }
  const home = ctx.homeOf(stop.key);
  if (!home || (home.lane.hidden && !inProject(home.lane, ctx.current))) return false;
  return home.session.archived || home.session.lastActivity >= ctx.cutoff || ctx.pinnedKeys.has(stop.key);
}

/** Tooltip text for the Back / Forward title-bar buttons. */
export function historyStopTitle(
  raw: string | null,
  word: string,
  none: string,
  keys: string,
  ctx: { boards: readonly BoardDoc[]; pageTitle?: (stop: PageStop) => string | null; sessionTitle: (key: string) => string | null },
): string {
  if (!raw) return `${none} (${keys})`;
  const stop = parseHistoryStop(raw);
  if (stop.kind === 'page') {
    const title = ctx.pageTitle?.(stop);
    return `${title ? `${word} to ${title}` : none} (${keys})`;
  }
  if (stop.kind === 'board') {
    const board = ctx.boards.find((b) => b.id === stop.boardId);
    const name = board ? middleTruncate(board.name, 40) : 'board';
    if (stop.sessionKey) {
      const sTitle = ctx.sessionTitle(stop.sessionKey);
      if (sTitle) return `${word} to ${middleTruncate(sTitle, 44)} · ${name} (${keys})`;
    }
    return `${word} to ${name} board (${keys})`;
  }
  const title = ctx.sessionTitle(stop.key);
  return `${title ? `${word} to ${middleTruncate(title, 60)}` : none} (${keys})`;
}

export interface TravelContext {
  showPage?: (stop: PageStop) => void;
  boards: readonly BoardDoc[];
  current: string;
  activeSessions: readonly SessionItem[];
  /** The archived sessions Sessions lists now (boardLists.ts `archivedListed`): every one with
   *  Done & Archived open, and with it shut, the Done ones a search finds. */
  archivedListed: readonly SessionItem[];
  homeOf: (key: string) => Placed | undefined;
  pickProject: (project: string) => void;
  pickBoard: (id: string, inProject?: string) => void;
  setView: (view: View) => void;
  setCanvasMode: (mode: CanvasMode) => void;
  setSelectedKey: (key: string | null) => void;
  kanbanNonAgentKey: (boardId: string) => string | null;
  setPendingKanbanNonAgent: (boardId: string | null) => void;
  clearDrill: () => void;
  setCanvasSelection: (batch: SelectionBatch) => void;
  focusCanvas: (id: string) => void;
  clearCanvasSelection: () => void;
  unfoldSessionRow: (rowKey: string) => void;
  revealSession: (laneId: string, key: string) => void;
  sayQueue: (msg: null) => void;
  setBoxFocus: (key: string) => void;
}

/** Picks the non-agent Kanban row key to restore when navigating back to a board stop without a session. */
export function resolveKanbanNonAgent(
  boardId: string,
  shownBoardId: string | undefined,
  savedByBoard: ReadonlyMap<string, string>,
  kanbanVisible: readonly { kind: string; key: string }[],
): string | null {
  const saved = savedByBoard.get(boardId);
  if (boardId === shownBoardId) {
    if (saved && kanbanVisible.some((r) => r.key === saved)) return saved;
    return kanbanVisible.find((r) => r.kind !== 'agent')?.key ?? null;
  }
  return saved ?? null;
}

/** Navigates the main window to a Back/Forward history stop. */
export function travelToStop(raw: string | null, box: boolean, ctx: TravelContext): void {
  if (!raw) return;
  const stop = parseHistoryStop(raw);
  if (stop.kind === 'page') {
    ctx.setPendingKanbanNonAgent(null);
    ctx.clearDrill();
    ctx.showPage?.(stop);
    ctx.sayQueue(null);
    return;
  }
  if (stop.kind === 'board') {
    const b = ctx.boards.find((x) => x.id === stop.boardId);
    if (!b) return;
    const switching = !!b.project && ctx.current !== ALL_PROJECTS && ctx.current !== b.project;
    if (switching) ctx.pickProject(b.project);
    ctx.pickBoard(b.id, switching ? b.project : undefined);
    ctx.clearDrill();
    const home = stop.sessionKey ? ctx.homeOf(stop.sessionKey) : undefined;
    if (stop.layout === 'kanban') {
      ctx.setView('kanban');
      if (home && stop.sessionKey) {
        ctx.setPendingKanbanNonAgent(null);
        ctx.setSelectedKey(`${home.lane.id}::${stop.sessionKey}`);
        if (box) ctx.setBoxFocus(`${home.lane.id}::${stop.sessionKey}`);
      } else {
        const key = ctx.kanbanNonAgentKey(b.id);
        ctx.setPendingKanbanNonAgent(key ? null : b.id);
        ctx.setSelectedKey(key);
      }
    } else {
      ctx.setPendingKanbanNonAgent(null);
      ctx.setCanvasMode(stop.layout === 'map' ? 'working-set' : 'board');
      ctx.setView('canvas');
      if (stop.sessionKey && home) {
        ctx.setCanvasSelection({ kind: 'one', item: { kind: 'ref', ref: 'session', key: stop.sessionKey, x: 0, y: 0, title: home.session.title } });
        ctx.focusCanvas(refId('session', stop.sessionKey));
        if (box) ctx.setBoxFocus(`${home.lane.id}::${stop.sessionKey}`);
      } else {
        ctx.setCanvasSelection(null);
        ctx.clearCanvasSelection();
      }
    }
    ctx.sayQueue(null);
    return;
  }

  ctx.setPendingKanbanNonAgent(null);
  const home = ctx.homeOf(stop.key);
  if (!home) return;
  ctx.clearDrill();
  const active = ctx.activeSessions.find((r) => r.session.key === stop.key);
  const row = active ?? ctx.archivedListed.find((r) => r.session.key === stop.key);
  if (row) {
    // An archived one listed is shown already: unfolding its section would open Archived, which
    // lists the rest too and stays open after the search.
    if (active) ctx.unfoldSessionRow(row.key);
    ctx.setView('sessions');
    ctx.setSelectedKey(row.key);
  } else {
    ctx.revealSession(home.lane.id, stop.key);
  }
  ctx.sayQueue(null);
  if (box) ctx.setBoxFocus(`${home.lane.id}::${stop.key}`);
}
