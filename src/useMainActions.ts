// Session, worktree, PR, and Kanban actions for the main window: opening targets, approving PRs,
// copying text, archiving with undo, following a moved session's copy, context menus, and focusing
// worktrees.

import { useCallback, useEffect, useMemo, type Dispatch, type MutableRefObject, type SetStateAction } from 'react';
import { openUrl, type Reveal } from './api';
import { archiveAhead, reviewAhead } from './ahead';
import { sessionItemOf, type Facets } from './boardLists';
import type { useBoards } from './boards/useBoards';
import type { Entities, RefKind } from './canvas/model';
import { showContextMenu, type MenuSpec } from './contextMenu';
import { useEditorIcons } from './editors';
import { count } from './format';
import { orderedGroupKeys, type useGroupPrefs } from './groupPrefs';
import { findMovedCopy } from './handoff';
import { boardOrderWith, columnWith, kanbanCardId, orderedIds, type KanbanActs } from './kanban';
import type { BoardRow } from './lanes';
import { useLatest } from './latest';
import { movedTargets } from './lineage';
import { laneCanOf, sessionCanOf, type MainHas, type MovingSession } from './mainCan';
import { helperActsOf } from './mainHelpers';
import type { useMainPrefs } from './mainPrefs';
import type { View } from './mainViews';
import * as menus from './menus';
import { openWhere, where } from './open';
import type { usePins } from './pins';
import { reviewedWords } from './prDraft';
import { errorText, type Report } from './report';
import { itemPrimaryHolds, todoAgent, todoPrompt, type TodoItem, type useTodoStore } from './todos';
import type { Board, Lane, Pr, PrItem, Session } from './types';
import type { Drill } from './ui/MainPanel';
import type { useMergeDone } from './ui/MergeDone';
import type { PrRowItem } from './ui/PrsView';
import type { SessionItem } from './ui/SessionsView';
import type { useToasts } from './ui/Toasts';
import type { useBoardLists } from './useBoardLists';
import type { useListPicks } from './useListPicks';
import type { useSettingsAt } from './useSettingsAt';
import type { useTodoView } from './useTodoView';
import type { useWaitingQueue } from './useWaitingQueue';

/** How long Sessions waits for a moved session's copy to be listed before letting it go: the
 *  minute its card on the desktop waits too (lib.rs `move_session`). */
const COPY_WAIT_MS = 60_000;
const NO_PICKS: readonly string[] = [];

type Row = BoardRow | PrRowItem | TodoItem;

export interface BasicActionsDeps {
  visible: readonly Row[];
  selected: Row | null;
  setSelectedKey: Dispatch<SetStateAction<string | null>>;
  setView: (v: View) => void;
  markSeen: (keys: string[]) => void;
  newSession: (at: { laneId: string | null; todo?: string | null; todos?: string[]; prompt?: string }) => void;
  report: Report;
  setToast: (msg: string) => void;
  track: ReturnType<typeof useToasts>['track'];
  setArchivedUndo: ReturnType<typeof useToasts>['setArchived'];
  reveal: MutableRefObject<(r: Reveal) => void>;
}

/** Core callbacks needed before `useListPicks` is constructed. */
export function useMainBasicActions(deps: BasicActionsDeps) {
  const { visible, selected, setSelectedKey, setView, markSeen, newSession, report, setToast, track, setArchivedUndo, reveal } = deps;

  const open = useCallback(
    (lane: Lane | null, targetId: string | null | undefined) => {
      if (!lane || !targetId) return;
      if (targetId.startsWith('s|') && targetId.endsWith('|hosted')) {
        const key = targetId.slice(2, -'|hosted'.length);
        reveal.current({ kind: 'session', laneId: lane.id, key });
        setView('sessions');
        if (!lane.sessions.some((s) => s.key === key && s.sideAnswer)) markSeen([key]);
        return;
      }
      openWhere(where(lane, targetId), { report, from: 'main' });
    },
    [report, markSeen, setView, reveal],
  );

  const openRow = useCallback(
    (row: Row | null) => {
      if (!row) return;
      if (row.kind === 'pr') {
        openUrl(row.pr.url).catch((e: unknown) => setToast(String(e)));
        return;
      }
      if (row.kind === 'todo') {
        const s = todoAgent(row);
        if (s) open(s.lane, s.session.openTarget);
        else newSession({ laneId: row.lane?.id ?? null, todo: row.todo.id, prompt: todoPrompt(row.todo, itemPrimaryHolds(row, Date.now())) });
        return;
      }
      open(row.lane, row.kind === 'agent' ? row.session.openTarget : row.lane.defaultTarget);
    },
    [open, newSession, setToast],
  );

  const approve = useCallback(
    (pr: PrItem) => {
      reviewAhead(pr, 'approve', '')
        .then((done) => setToast(reviewedWords('approve', pr.number, done)))
        .catch((e: unknown) => setToast(errorText(e)));
    },
    [setToast],
  );

  const approveAll = useCallback(
    (prs: PrItem[]) => {
      const wrong: string[] = [];
      let approved = 0;
      const each = prs.reduce<Promise<void>>(
        (before, p) =>
          reviewAhead(p, 'approve', '', false, null, before).then(
            () => void approved++,
            (e: unknown) => void wrong.push(`Couldn’t approve #${p.number}: ${errorText(e).replace(/\.$/, '')}.`),
          ),
        Promise.resolve(),
      );
      void track(`Approving ${count(prs.length, 'PR')}…`, each).then(() => setToast([approved > 0 ? `Approved ${count(approved, 'PR')}.` : '', ...wrong].filter(Boolean).join(' ')));
    },
    [setToast, track],
  );

  const copy = useCallback(
    (text: string | null | undefined, what: string) => {
      if (!text) return;
      navigator.clipboard
        .writeText(text)
        .then(() => setToast(`Copied the ${what}.`))
        .catch(() => setToast(`Couldn't copy the ${what}.`));
    },
    [setToast],
  );

  const move = useCallback(
    (delta: number) => {
      if (visible.length === 0) return;
      const i = selected ? visible.indexOf(selected) : -1;
      const next = visible[Math.min(visible.length - 1, Math.max(0, i + delta))];
      if (next) setSelectedKey(next.key);
    },
    [visible, selected, setSelectedKey],
  );

  const setArchived = useCallback(
    (keys: string[], archived: boolean, title: string) => {
      setArchivedUndo(archived ? { keys, title, message: keys.length > 1 ? `Archived ${keys.length} sessions.` : undefined } : null);
      Promise.all(keys.map((key) => archiveAhead(key, archived))).catch((e: unknown) => {
        setArchivedUndo(null);
        setToast(errorText(e));
      });
    },
    [setArchivedUndo, setToast],
  );

  return { open, openRow, approve, approveAll, copy, move, setArchived };
}

export interface MainActionsDeps {
  board: Board | null;
  prefs: ReturnType<typeof useMainPrefs>;
  lists: ReturnType<typeof useBoardLists>;
  boards: ReturnType<typeof useBoards>;
  toasts: ReturnType<typeof useToasts>;
  todoStore: ReturnType<typeof useTodoStore>;
  todoView: ReturnType<typeof useTodoView>;
  groupPrefs: ReturnType<typeof useGroupPrefs>;
  selected: Row | null;
  setSelectedKey: Dispatch<SetStateAction<string | null>>;
  panelFrom: string | null;
  drill: Drill | null;
  setDrill: Dispatch<SetStateAction<Drill | null>>;
  moving: MovingSession | null;
  setMoving: Dispatch<SetStateAction<MovingSession | null>>;
  activeSessions: SessionItem[];
  canvasEntities: Entities;
  applyBoard: (op: Parameters<ReturnType<typeof useBoards>['apply']>[0]) => Promise<unknown>;
  showOnCanvas: (ref: RefKind, key: string) => void;
  unfoldSessionRow: (key: string) => boolean;
  clearFilters: () => void;
  setQuery: (q: string) => void;
  open: (lane: Lane | null, targetId: string | null | undefined) => void;
  openRow: (row: Row | null) => void;
  setArchived: (keys: string[], archived: boolean, title: string) => void;
  newSession: (at: { laneId: string | null; todo?: string | null; todos?: string[]; prompt?: string }) => void;
  reveal: MutableRefObject<(r: Reveal) => void>;
  queue: ReturnType<typeof useWaitingQueue<SessionItem, boolean>>;
  leftAndOn: (s: Session, done: menus.Left) => void;
  picks: ReturnType<typeof useListPicks>;
  sessionPins: ReturnType<typeof usePins>;
  lanePins: ReturnType<typeof usePins>;
  onDesktop: ReturnType<typeof menus.useDesktopPins>;
  keptSessions: ReadonlySet<string>;
  mergingDone: ReturnType<typeof useMergeDone>;
  doneHelpers: menus.DoneHelpersCan | undefined;
  boardItems: MainHas['boardItems'];
  facets: Facets;
  setFacets: Dispatch<SetStateAction<Facets>>;
  focusBox: () => void;
  setRenaming: Dispatch<SetStateAction<string | null>>;
  setPreviewFor: Dispatch<SetStateAction<string | null>>;
  openSettings: ReturnType<typeof useSettingsAt>['openSettings'];
  setCleaning: Dispatch<SetStateAction<Lane[] | null>>;
}

export function useMainActions(deps: MainActionsDeps) {
  const {
    board,
    prefs,
    lists,
    boards,
    toasts,
    todoStore,
    todoView,
    groupPrefs,
    selected,
    setSelectedKey,
    panelFrom,
    drill,
    setDrill,
    moving,
    setMoving,
    activeSessions,
    canvasEntities,
    applyBoard,
    showOnCanvas,
    unfoldSessionRow,
    clearFilters,
    setQuery,
    open,
    openRow,
    setArchived,
    newSession,
    reveal,
    queue,
    leftAndOn,
    picks,
    sessionPins,
    lanePins,
    onDesktop,
    keptSessions,
    mergingDone,
    doneHelpers,
    boardItems,
    facets,
    setFacets,
    focusBox,
    setRenaming,
    setPreviewFor,
    openSettings,
    setCleaning,
  } = deps;
  const { view, setView, sessionGroup, helpersShown, toggleHelpers, setHelpersShownList } = prefs;
  const { lanes, rawLanes, homes, allHomes, archivedItems, pinnedRows, groupedSecs, kanbanCols, helpersOf, runsOf, sidesOf } = lists;
  const { report, setToast, setArchived: setArchivedUndo, setTodoUndo } = toasts;
  const shownBoard = boards.board;

  const picking = picks.sessions.rows.length > 0;
  useEffect(() => {
    if (!moving) return;
    if (selected?.key !== moving.from.key || picking) {
      setMoving(null);
      return;
    }
    // The board's every session: the one it moved from is archived as its move is noted.
    const copyFound = moving.to === 'origin' ? findMovedCopy(rawLanes, moving.from.session.key, null, moving.known) : moving.to ? homes.get(moving.to) : undefined;
    if (!copyFound) return;
    setMoving(null);
    const row = activeSessions.find((r) => r.session.key === copyFound.session.key);
    if (row) {
      unfoldSessionRow(row.key);
      setSelectedKey(row.key);
    } else {
      reveal.current({ kind: 'session', laneId: copyFound.lane.id, key: copyFound.session.key });
    }
    if (drill?.from === moving.from.key) setDrill({ ...drill, from: row?.key ?? sessionItemOf(copyFound).key });
  }, [moving, selected?.key, picking, rawLanes, homes, activeSessions, unfoldSessionRow, reveal, drill, setMoving, setSelectedKey, setDrill]);

  useEffect(() => {
    if (!moving?.to) return;
    const t = window.setTimeout(() => setMoving(null), COPY_WAIT_MS);
    return () => window.clearTimeout(t);
  }, [moving?.to, setMoving]);

  const openLanePr = (lane: Lane) => {
    if (lane.pr) openUrl(lane.pr.url).catch((e: unknown) => setToast(String(e)));
  };

  const showPrOf = (p: Pick<Pr, 'url'>, row?: { key: string; select: () => void }) => {
    const item = board?.prs.find((x) => x.url === p.url);
    if (!item) {
      openUrl(p.url).catch((e: unknown) => setToast(String(e)));
      return;
    }
    const from = row?.key ?? panelFrom;
    if ((view !== 'sessions' && view !== 'todo' && view !== 'kanban') || !from) {
      reveal.current({ kind: 'pr', key: item.key });
      return;
    }
    row?.select();
    setDrill({ from, key: item.key, kind: 'pr' });
  };

  const toggleLanePin = useCallback((lane: Lane) => lanePins.toggle(lane.id), [lanePins]);

  const todoItemsRef = useLatest(todoView.todoMenuItems);
  const editorIcons = useEditorIcons(board?.apps);
  const editors = board ? { apps: board.apps, icons: editorIcons } : undefined;
  const mainHas: MainHas = {
    report,
    view,
    open,
    board,
    editors,
    newSession,
    todoItems: todoItemsRef,
    sessionPins,
    lanePins,
    toggleLanePin,
    onDesktop,
    keptSessions,
    setRenaming,
    leftAndOn,
    setArchived,
    setArchivedUndo,
    queue,
    mergingDone,
    doneHelpers,
    selected,
    setMoving,
    boardItems,
    helpersOf,
    runsOf,
    sidesOf,
    helpersShown,
    toggleHelpers,
    todoStore,
    setPreviewFor,
    openSettings,
    setCleaning,
  };
  const sessionCan = (lane: Lane, s: Session, pin: 'session' | 'worktree') => sessionCanOf(mainHas, lane, s, pin);
  const sessionMenuSpec = (lane: Lane, s: Session, pin: 'session' | 'worktree'): MenuSpec => menus.sessionMenu(lane, s, sessionCan(lane, s, pin));
  const sessionMenu = (lane: Lane, s: Session, pin: 'session' | 'worktree') => void showContextMenu(sessionMenuSpec(lane, s, pin)).catch((e: unknown) => setToast(String(e)));

  const movedByKey = useMemo(() => movedTargets(allHomes), [allHomes]);
  const { showSideOf, helperActions } = helperActsOf({ homes, archivedItems, picks, focusBox, facets, setFacets, setHelpersShownList, sessionRows: activeSessions, lanes, openRow, sessionMenu });

  const laneCan = (lane: Lane) => laneCanOf(mainHas, lane);
  const laneMenuSpec = (lane: Lane): MenuSpec => menus.laneMenu(lane, laneCan(lane));
  const actionsRef = useLatest({
    session: (lane: Lane, s: Session, pin: 'session' | 'worktree') => menus.sessionActions(lane, s, sessionCan(lane, s, pin)),
    lane: (lane: Lane) => menus.laneActions(lane, laneCan(lane)),
  });
  const laneMenu = (lane: Lane) => void showContextMenu(laneMenuSpec(lane)).catch((e: unknown) => setToast(String(e)));

  const markSessionDone = (r: SessionItem) => {
    const done = actionsRef.current.session(r.lane, r.session, 'session').done;
    if (done) done.run();
    else setToast('It’s archived already.');
  };
  const kanbanActs: KanbanActs = {
    run: todoStore.run,
    start: todoView.startForTodo,
    markDone: markSessionDone,
    order: (card, column, index) => {
      if (!shownBoard) return;
      const seq = columnWith(orderedIds(kanbanCols.find((c) => c.id === column)?.cards ?? []), kanbanCardId(card), index);
      void applyBoard({ op: 'order', id: shownBoard.id, order: boardOrderWith(shownBoard.order ?? [], seq) });
    },
    place: (card, column) => {
      if (shownBoard) void applyBoard({ op: 'place', id: shownBoard.id, card: kanbanCardId(card), column });
    },
    said: (message, undo) => setTodoUndo({ message, undo }),
  };

  const movePinnedSession = useCallback(
    (key: string, index: number) => sessionPins.move(pinnedRows.map((r) => r.session.key), key, index),
    [sessionPins, pinnedRows],
  );
  const orderedLanes = useMemo(() => (sessionGroup === 'worktree' ? orderedGroupKeys(groupedSecs) : NO_PICKS), [sessionGroup, groupedSecs]);
  const moveGroupLane = useCallback((id: string, index: number) => groupPrefs.placeGroup('worktree', orderedLanes, id, index), [groupPrefs, orderedLanes]);

  const focusLane = (lane: Lane, row?: { key: string; select: () => void }, moved = false) => {
    if (!moved && view === 'canvas' && shownBoard && canvasEntities.lanes.has(lane.id)) {
      showOnCanvas('worktree', lane.id);
      return;
    }
    if (!moved && view === 'sessions' && unfoldSessionRow(lane.id)) {
      setDrill(null);
      setSelectedKey(lane.id);
      return;
    }
    const from = moved ? null : (row?.key ?? panelFrom);
    if (view !== 'canvas' && from) {
      row?.select();
      setDrill({ from, key: lane.id, kind: 'lane' });
      return;
    }
    setView('sessions');
    clearFilters();
    setQuery('');
    setDrill(null);
    setSelectedKey(lane.id);
  };

  return {
    openLanePr,
    showPrOf,
    toggleLanePin,
    sessionMenuSpec,
    sessionMenu,
    laneMenuSpec,
    laneMenu,
    actionsRef,
    movedByKey,
    showSideOf,
    helperActions,
    kanbanActs,
    movePinnedSession,
    orderedLanes,
    moveGroupLane,
    focusLane,
  };
}
