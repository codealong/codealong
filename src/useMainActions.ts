// Session, worktree, PR, and Kanban actions for the main window: opening targets, approving PRs,
// copying text, archiving with undo, following a moved session's copy, context menus, and focusing
// worktrees.

import { useCallback, useEffect, useMemo, type Dispatch, type MutableRefObject, type SetStateAction } from 'react';
import { openUrl, type Reveal } from './api';
import { archiveAhead, reviewAhead } from './ahead';
import type { KanbanColumn } from './boardKanban';
import { sessionItemOf, type Facets } from './boardLists';
import type { useBoards } from './boards/useBoards';
import { refId } from './canvas/model';
import { showContextMenu, type MenuSpec } from './contextMenu';
import { useEditorIcons } from './editors';
import { count } from './format';
import { orderedGroupKeys, type useGroupPrefs } from './groupPrefs';
import { findMovedCopy } from './handoff';
import { boardOrderWith, columnWith, kanbanCardId, kanbanStep, orderedIds, type KanbanActs } from './kanban';
import type { BoardRow } from './lanes';
import { useLatest } from './latest';
import { botStarters, movedTargets } from './lineage';
import { laneCanOf, selectFinishedAction, sessionCanOf, type MainHas, type MovingSession } from './mainCan';
import { helperActsOf } from './mainHelpers';
import { reorderKey } from './mainKeys';
import type { useMainPrefs } from './mainPrefs';
import type { View } from './mainViews';
import * as menus from './menus';
import { botMenu, botOfStandIn, isStandIn, type useBotOrder } from './bots';
import { openBotArchive, openBotDelete, openBotDialog } from './botDialog';
import { hostedKey, openWhere, where } from './open';
import type { usePins } from './pins';
import { bare } from './platform';
import { notReviewedWords, reviewedWords } from './prDraft';
import { errorText, reportHow, type Report } from './report';
import { itemPrimaryHolds, todoAgent, todoPrompt, type TodoItem, type useTodoStore } from './todos';
import type { Board, DevicesView, Lane, Pr, PrItem, Session, Todo } from './types';
import type { Drill } from './ui/MainPanel';
import type { useMergeDone } from './ui/MergeDone';
import type { PrRowItem } from './ui/PrsView';
import type { SessionItem } from './ui/SessionsView';
import type { useToasts } from './ui/Toasts';
import type { useBoardLists } from './useBoardLists';
import type { useListPicks } from './useListPicks';
import type { useMainCanvas } from './useMainCanvas';
import type { useSettingsAt } from './useSettingsAt';
import type { useTodoView } from './useTodoView';
import type { useWaitingQueue } from './useWaitingQueue';

/** How long Sessions waits for a moved session's copy to be listed before letting it go: the
 *  minute its card on the desktop waits too (lib.rs `move_session`). */
const COPY_WAIT_MS = 60_000;

/** A fork can start from another row's context menu. Follow it unless the user
 *  changed the selection or left that view while the copy was being made. */
function leftSource(moving: MovingSession, selected: string | undefined, view: View): boolean {
  return moving.fork ? selected !== moving.fork.over || view !== moving.fork.view : selected !== moving.from.key;
}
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
      // A session Codealong runs lives in its panel here: Sessions, with it selected.
      const key = hostedKey(targetId);
      if (key) {
        reveal.current({ kind: 'session', laneId: lane.id, key });
        setView('sessions');
        // What a side conversation answered goes with being seen, and its panel has yet to show it.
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
        // A todo opens its agent where it lives: its primary session while that runs, else the
        // live one, else the latest. Without one, it's time to start one.
        const s = todoAgent(row);
        if (s) open(s.lane, s.session.openTarget);
        else newSession({ laneId: row.lane?.id ?? null, todo: row.todo.id, prompt: todoPrompt(row.todo, itemPrimaryHolds(row, Date.now())) });
        return;
      }
      open(row.lane, row.kind === 'agent' ? row.session.openTarget : row.lane.defaultTarget);
    },
    [open, newSession, setToast],
  );

  /** Approves a PR as you, in one click. */
  const approve = useCallback(
    (pr: PrItem) => {
      reviewAhead(pr, 'approve', '')
        .then((done) => report.info(reviewedWords('approve', pr.number, done)))
        .catch((e: unknown) => report.error(errorText(e)));
    },
    [report],
  );

  /** Approves several PRs as you, one after another, and says how it went. */
  const approveAll = useCallback(
    (prs: PrItem[]) => {
      const wrong: string[] = [];
      let approved = 0;
      // All of them show approved, and on their way, at once; GitHub is asked one after another.
      const each = prs.reduce<Promise<void>>(
        (before, p) =>
          reviewAhead(p, 'approve', '', false, null, before).then(
            () => void approved++,
            (e: unknown) => void wrong.push(`${notReviewedWords('approve', p.number, errorText(e)).replace(/\.$/, '')}.`),
          ),
        Promise.resolve(),
      );
      void track(`Approving ${count(prs.length, 'PR')}…`, each).then(() => reportHow(report, [approved > 0 ? `Approved ${count(approved, 'PR')}.` : '', ...wrong].filter(Boolean).join(' '), wrong.length > 0));
    },
    [report, track],
  );

  const copy = useCallback(
    (text: string | null | undefined, what: string) => {
      if (!text) return;
      navigator.clipboard
        .writeText(text)
        .then(() => report.info(`Copied the ${what}.`))
        .catch(() => report.error(`Couldn't copy the ${what}.`));
    },
    [report],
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

  /** Archives sessions (Codex threads in Codex itself), or unarchives them; archived, they can
   *  be put back from the toast. `title` is what it says of one. */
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
  /** Your other devices, whose sessions' menus open terminals there (`DeviceView.terminals`). */
  devices: DevicesView | null;
  prefs: ReturnType<typeof useMainPrefs>;
  lists: ReturnType<typeof useBoardLists>;
  boards: ReturnType<typeof useBoards>;
  toasts: ReturnType<typeof useToasts>;
  todoStore: ReturnType<typeof useTodoStore>;
  todoView: ReturnType<typeof useTodoView>;
  groupPrefs: ReturnType<typeof useGroupPrefs>;
  botOrder: ReturnType<typeof useBotOrder>;
  mainCanvas: ReturnType<typeof useMainCanvas>;
  columnOpen: (c: KanbanColumn) => boolean;
  selected: Row | null;
  setSelectedKey: Dispatch<SetStateAction<string | null>>;
  panelFrom: string | null;
  drill: Drill | null;
  setDrill: Dispatch<SetStateAction<Drill | null>>;
  moving: MovingSession | null;
  setBoxFocus: (key: string) => void;
  setMoving: Dispatch<SetStateAction<MovingSession | null>>;
  activeSessions: SessionItem[];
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
  setDeleting: Dispatch<SetStateAction<Lane | null>>;
}

export function useMainActions(deps: MainActionsDeps) {
  const {
    board,
    devices,
    prefs,
    lists,
    boards,
    toasts,
    todoStore,
    todoView,
    groupPrefs,
    botOrder,
    mainCanvas,
    columnOpen,
    selected,
    setSelectedKey,
    panelFrom,
    drill,
    setDrill,
    moving,
    setBoxFocus,
    setMoving,
    activeSessions,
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
    setDeleting,
  } = deps;
  const { view, setView, sessionGroup, helpersShown, toggleHelpers, setHelpersShownList } = prefs;
  const { lanes, rawLanes, homes, allHomes, archivedItems, pinnedRows, groupedSecs, kanbanCols, helpersOf, runsOf, sidesOf } = lists;
  const { report, setToast, setArchived: setArchivedUndo, setTodoUndo } = toasts;
  const { entities: canvasEntities, applyBoard, showOnCanvas, hasSpatial, focusIds: focusCanvasIds } = mainCanvas;
  const shownBoard = boards.board;

  // A session moved from Sessions' panel (`moving`): once the board lists its copy, the copy is
  // selected where the list has it, else shown as Open in main window shows a session, since the
  // filters may leave it out. A PR opened from its chip meanwhile stays in the panel, its way
  // back going to the copy. Another row selected or rows picked together let it go, as does a
  // copy that isn't listed within a minute.
  const picking = picks.sessions.rows.length > 0;
  useEffect(() => {
    if (!moving) return;
    if (leftSource(moving, selected?.key, view) || picking) {
      setMoving(null);
      return;
    }
    // The board's every session: the one it moved from is archived as its move is noted.
    const copyFound = moving.to === 'origin' ? findMovedCopy(rawLanes, moving.from.session.key, null, moving.known) : moving.to ? homes.get(moving.to) : undefined;
    if (!copyFound) return;
    setMoving(null);
    const row = activeSessions.find((r) => r.session.key === copyFound.session.key);
    const key = row?.key ?? sessionItemOf(copyFound).key;
    if (moving.fork) setBoxFocus(key);
    if (row && view === 'sessions') {
      unfoldSessionRow(row.key);
      setSelectedKey(row.key);
    } else {
      reveal.current({ kind: 'session', laneId: copyFound.lane.id, key: copyFound.session.key });
    }
    // After the reveal, which puts away whatever the panel was showing in the session's place.
    if (drill?.from === moving.from.key) setDrill({ ...drill, from: key });
  }, [moving, view, setBoxFocus, selected?.key, picking, rawLanes, homes, activeSessions, unfoldSessionRow, reveal, drill, setMoving, setSelectedKey, setDrill]);

  useEffect(() => {
    if (!moving?.to) return;
    const t = window.setTimeout(() => setMoving(null), COPY_WAIT_MS);
    return () => window.clearTimeout(t);
  }, [moving?.to, setMoving]);

  /** Opens a worktree's PR on GitHub: a double-click on its chip. */
  const openLanePr = (lane: Lane) => {
    if (lane.pr) openUrl(lane.pr.url).catch((e: unknown) => setToast(String(e)));
  };

  /** A click on a PR's chip, or on a link to it in a panel (PrLink.tsx), wherever this window shows
   *  one. In Sessions, Todo and Kanban, the PR's panel shows in place of the one beside the
   *  list, with the way back to it (`drill`), so the list stays as it was; a chip on a list's row
   *  selects the row first (`row`), so the way back is to its panel. Elsewhere (including PRs and
   *  the canvas), `reveal` switches to PRs and selects the PR's row. A PR the board doesn't list
   *  has no panel here, so it opens on GitHub instead. */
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

  /** Pins or unpins a worktree. Its lines keep their keys as the row moves, so what was selected stays selected. */
  const toggleLanePin = useCallback((lane: Lane) => lanePins.toggle(lane.id), [lanePins]);

  const todoItemsRef = useLatest(todoView.todoMenuItems);
  const editorIcons = useEditorIcons(board?.apps);
  const editors = board ? { apps: board.apps, icons: editorIcons } : undefined;
  /** What this window can do to a session and to a worktree, for their menus and its keys, which
   *  run the same actions (mainCan.ts), from what this render has. */
  const mainHas: MainHas = {
    report,
    view,
    open,
    board,
    devices,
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
    selectFinished: (lane, s) =>
      selectFinishedAction(lists.sessionRows, lane, s, (keys) => {
        picks.worktrees.clear();
        picks.sessions.these(keys);
      }),
    todoStore,
    setPreviewFor,
    openSettings,
    setCleaning,
    setDeleting,
  };
  /**
   * A session's right-click menu, as every window has it (menus.ts), with what only this window
   * does: rename it in a sheet, add it to a todo, pin it, add it to the canvas, undo an archive.
   * Callers pass `pin: 'session'` (Sessions, Schedules, Kanban, Canvas, the Session panel, and
   * helper cards) to pin the session itself, or `'worktree'` (session entries in the Todo/PR
   * panels and the `usePrLinks` link host used by `SessionLink`/`PrLink`) to pin its worktree.
   */
  const sessionCan = (lane: Lane, s: Session, pin: 'session' | 'worktree') => sessionCanOf(mainHas, lane, s, pin);
  // A bot's stand-in (bots.ts) is no session: its menu is its bot's.
  const sessionMenuSpec = (lane: Lane, s: Session, pin: 'session' | 'worktree'): MenuSpec => {
    const bot = isStandIn(s) ? botOfStandIn(board?.bots, s.key) : undefined;
    return bot ? botMenu(bot, report, () => openBotDialog(bot), () => openBotDelete(bot), { desktop: onDesktop, archive: () => openBotArchive(bot), call: menus.callItem(s, report) }) : menus.sessionMenu(lane, s, sessionCan(lane, s, pin));
  };
  const sessionMenu = (lane: Lane, s: Session, pin: 'session' | 'worktree') => void showContextMenu(sessionMenuSpec(lane, s, pin)).catch((e: unknown) => setToast(String(e)));

  // A helpers chip's card (HelpersCard.tsx, mainHelpers.ts): a helper shown in Sessions, under its
  // session, which lists it first when it doesn't yet (a finished one), with its conversation in
  // the panel; opened where it runs, listed so too, since one Codealong runs opens in its panel
  // here; its menu. And a side conversation's row under its session, or a row of its chip's card:
  // the session selected, and the side conversation above its box, which takes what's typed.
  const movedByKey = useMemo(() => movedTargets(allHomes), [allHomes]);
  // The bot that started each full session a bot started, which its row names (lineage.ts `botStarters`).
  const botStartersByKey = useMemo(() => botStarters(allHomes, board?.bots), [allHomes, board?.bots]);
  const { showSideOf, helperActions } = helperActsOf({ homes, archivedItems, picks, focusBox, facets, setFacets, setHelpersShownList, sessionRows: activeSessions, lanes, openRow, sessionMenu });

  /** A worktree's right-click menu, as every window has it (menus.ts), with this window's own. */
  const laneCan = (lane: Lane) => laneCanOf(mainHas, lane);
  const laneMenuSpec = (lane: Lane): MenuSpec => menus.laneMenu(lane, laneCan(lane));
  // The keys run the same actions, as this render has them.
  const actionsRef = useLatest({
    session: (lane: Lane, s: Session, pin: 'session' | 'worktree') => menus.sessionActions(lane, s, sessionCan(lane, s, pin)),
    lane: (lane: Lane) => menus.laneActions(lane, laneCan(lane)),
  });
  const laneMenu = (lane: Lane) => void showContextMenu(laneMenuSpec(lane)).catch((e: unknown) => setToast(String(e)));

  // What a card dropped on the Kanban view does it with (kanban.ts): the todo store, the quick
  // panel, a session's own Mark as done, and the toast's Undo.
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

  // The Kanban view's arrows: up and down a column, left and right across them (kanban.ts); and
  // ⌃⌘↑ ⌃⌘↓, which move the card selected up or down a column that keeps your order, as a drag does.
  const kanbanKeys = useLatest((e: KeyboardEvent): boolean => {
    const reorder = view === 'kanban' ? reorderKey(e) : 0;
    if (reorder) {
      const col = kanbanCols.find((c) => c.cards.some((x) => x.key === selected?.key));
      const at = col?.cards.findIndex((x) => x.key === selected?.key) ?? -1;
      if (!col || at < 0 || col.column?.sort !== 'hand' || todoView.pickedKeys.size > 0) return false;
      e.preventDefault();
      // Insertion points: one up is the card's own index less one; one down is two past it.
      kanbanActs.order(col.cards[at], col.id, reorder < 0 ? at - 1 : at + 2);
      return true;
    }
    const dir = ({ ArrowUp: 'up', ArrowDown: 'down', ArrowLeft: 'left', ArrowRight: 'right' } as const)[e.key as 'ArrowUp'];
    if (view !== 'kanban' || !dir || !bare(e)) return false;
    e.preventDefault();
    const to = kanbanStep(kanbanCols, selected?.key ?? null, dir, columnOpen);
    if (to) {
      todoView.clearPick();
      setSelectedKey(to);
    }
    return true;
  });

  /** Moves a pinned session to insertion point `index` among the pinned ones showing. */
  const movePinnedSession = useCallback(
    (key: string, index: number) => sessionPins.move(pinnedRows.map((r) => r.session.key), key, index),
    [sessionPins, pinnedRows],
  );
  // The worktree headings showing in Sessions grouped by worktree, for ⌃⌘↑ / ⌃⌘↓ reordering.
  const orderedLanes = useMemo(() => (sessionGroup === 'worktree' ? orderedGroupKeys(groupedSecs) : NO_PICKS), [sessionGroup, groupedSecs]);
  const moveGroupLane = useCallback((id: string, index: number) => groupPrefs.placeGroup('worktree', orderedLanes, id, index), [groupPrefs, orderedLanes]);
  /** Moves a bot's row under Bots, by its session's key, to insertion point `index` among the bots'. */
  const moveBot = useCallback((key: string, index: number) => botOrder.move(board?.bots ?? [], lists.botsListed, key, index), [botOrder, board?.bots, lists.botsListed]);
  // Which bots Sessions lists in rows under Bots: the active ones, or every one.
  const showBots = botOrder.setShown;

  /** Shows a worktree: on the canvas its card; in Sessions grouped by worktree its heading,
   *  selected; else its panel in place of the one beside the list, with the way back to it
   *  (`drill`), from `row` where a row's menu asked (selecting the row), or from what the panel
   *  shows. With no panel to show it from, or in another project than the one shown (`moved`),
   *  selected in Sessions, its heading or not (`chosenLane`). */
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

  const showLaneFromPanel = (lane: Lane) => {
    if (hasSpatial('worktree', lane.id)) focusCanvasIds([refId('worktree', lane.id)]);
    else focusLane(lane);
  };
  const showSessionFromPanel = (lane: Lane, session: Session) => {
    if (hasSpatial('session', session.key)) focusCanvasIds([refId('session', session.key)]);
    else if (lane.teammate) reveal.current({ kind: 'teammate', key: session.key, project: lane.project });
    else reveal.current({ kind: 'session', laneId: lane.id, key: session.key });
  };
  const showTodoFromPanel = (t: Todo) => {
    if (hasSpatial('todo', t.id)) focusCanvasIds([refId('todo', t.id)]);
    else {
      // From a session shown in this todo's own panel: back to the todo.
      setDrill(null);
      todoView.showTodo(t);
    }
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
    botStartersByKey,
    showSideOf,
    helperActions,
    kanbanActs,
    kanbanKeys,
    movePinnedSession,
    moveBot,
    showBots,
    showArchivedBots: botOrder.setShowArchivedBots,
    orderedLanes,
    moveGroupLane,
    focusLane,
    showLaneFromPanel,
    showSessionFromPanel,
    showTodoFromPanel,
  };
}
