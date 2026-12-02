// The main window. One project at a time, picked in the switcher at top left. The sidebar
// picks the view and narrows it: device, how recently active, status, and views you saved
// (Sidebar.tsx); it collapses to a rail. The main area has five views: Sessions lists every session,
// pinned ones first in your order; Worktrees lists pinned worktrees in your order, then every
// other worktree once, in Needs you, Working, Your turn, In review, Idle or Merged, with a line
// for each agent that needs you, is working or just finished; PRs lists the project's pull
// requests; Todo lists work you mean to hand an agent, and the sessions on it; the Board view
// shows one of the project's boards (boards/model.ts) as Kanban, in columns (KanbanView.tsx), or
// as Canvas, laid out in space to be remembered by where it is (CanvasView.tsx).
// The box in the middle of the title bar opens the quick panel, the way into finding and starting
// anything; ⌘F finds in the whole window, as a browser's find does (ui/WindowFind.tsx), and ⌥⌘F
// filters the view's list (ui/ListBar.tsx).
// Keyboard map: the design system's Surfaces page.

import { useCallback, useEffect, useMemo, useRef, useState, type CSSProperties, type Dispatch, type SetStateAction } from 'react';
import { showContextMenu } from './contextMenu';
import { homeOf, type BoardRow, type Filter } from './lanes';
import { openUrl, orderAccounts, refreshUsage, setPinned, setPinnedPrs, setPinnedWorktrees, showQuick, windowLabel, type Reveal } from './api';
import * as menus from './menus';
import { prRefOf } from './prLinks';
import { seenAhead } from './ahead';
import { usePins } from './pins';
import { tryAgain } from './review';
import { statusSection, useTodoStore, type TodoItem } from './todos';
import type { Lane, ScheduleItem, Session, Todo } from './types';
import { useKeptSessions } from './kept';
import { shortOf, type DeviceFilter } from './devices';
import { NEW_PROJECT } from './ui/SettingsDialog';
import { useMergeDone } from './ui/MergeDone';
import { focusAtEnd } from './ui/focusTrap';
import { useDoneHelpers } from './ui/DoneHelpers';
import { Button, cx } from './ui/primitives';
import { ALL_PROJECTS, ProjectSwitcher } from './ui/ProjectSwitcher';
import { ProjectIcons, projectIconMap, ProjectShown } from './ui/ProjectSaid';
import { usePrLinks } from './ui/PrLink';
import type { PrRowItem } from './ui/PrsView';
import { Resizer } from './ui/Resizer';
import { freeScopes } from './orchestrators';
import { headItem, type SessionItem } from './ui/SessionsView';
import type { RepoName } from './groups';
import { useGroupPrefs } from './groupPrefs';
import { FilterChips } from './ui/ListBar';
import { TodoComposer } from './ui/TodoView';
import { HarnessSchedulePanel, SchedulePanel } from './ui/SchedulePanel';
import { scheduleOf } from './schedules';
import { kanbanStep } from './kanban';
import { refId } from './canvas/model';
import { columnsOf, takesAll } from './boards/model';
import { columnOf } from './boards/rules';
import { useBoardAsks } from './boards/useBoardAsks';
import { useBoardEdits } from './boards/useBoardEdits';
import { useBoards } from './boards/useBoards';
import { ThemeSwitch } from './ui/ThemeSwitch';
import { StatusBar } from './ui/StatusBar';
import { Notices } from './ui/Notices';
import { noticeId } from './notices';
import { analyticsTitle, Sidebar } from './ui/Sidebar';
import { newSavedId } from './savedViews';
import { useNow } from './ui/useNow';
import { errorText } from './report';
import { useBoardHistory } from './useBoardHistory';
import { inOrder, queueKinds } from './queue';
import { SESSION_READS, shownSession as queueShown, useWaitingQueue } from './useWaitingQueue';
import { useViewQueues } from './useViewQueues';
import { useBoard } from './useBoard';
import { useDeviceLanes, useDevices, useObserve } from './useDevices';
import { useTextSearch } from './useTextSearch';
import { useLatest } from './latest';
import { reorderKey, useMainKeys } from './mainKeys';
import { HISTORY_KEY, useMainPrefs, WINDOW_PROJECT } from './mainPrefs';
import { accountActsOf } from './accountActs';
import { cardActsOf } from './canvas/cardActs';
import type { MovingSession } from './mainCan';
import { panelKindOf, panelMaxed, selectedRow, shownSessionOf } from './mainSelection';
import { viewGroupActs, type GroupsHas } from './mainGroups';
import { AGES, type Age, type View } from './mainViews';
import { useBarPlace } from './useBarPlace';
import { useListFind } from './useListFind';
import { useListPicks } from './useListPicks';
import type { SelectHow } from './picks';
import { useNewSession } from './useNewSession';
import { usePrMenus } from './usePrMenus';
import { useRevealAsks } from './useRevealAsks';
import { useRevealFind } from './useRevealFind';
import { useSavedViews } from './useSavedViews';
import { useSchedulesView } from './useSchedulesView';
import { useSettingsAt } from './useSettingsAt';
import { useShownNotices } from './useShownNotices';
import { useShownTerminal } from './useShownTerminal';
import { useZoomReload } from './useZoomReload';
import { useTodoView } from './useTodoView';
import { MainBar } from './ui/MainBar';
import { MainBoardList } from './ui/MainBoardList';
import { MainDialogs } from './ui/MainDialogs';
import { canvasBatchKeys, canvasPanelKind, canvasPicked, MainPanel, type Drill } from './ui/MainPanel';
import { showPrTab } from './ui/PrInspector';
import { Toasts, useToasts } from './ui/Toasts';
import { NewSessionPanel } from './ui/NewSession';
import { MeetingOffered } from './ui/Meeting';
import { currentProject, togglePick, projectsOf, type FacetId, type Facets } from './boardLists';
import { columnShown, type KanbanColumn } from './boardKanban';
import { neededArchivedKeysOf, useArchivedSessions } from './useArchivedSessions';
import { useBoardLists } from './useBoardLists';
import { activeSessionRows, groupOfRow, sectionOfRow, useSectionFolds } from './sectionFolds';
import { bare, keysIn } from './platform';
import { domIdOf, useMainReveal } from './useMainReveal';
import { useMainActions, useMainBasicActions } from './useMainActions';
import { useMainCanvas } from './useMainCanvas';
import { useMainSidebar } from './useMainSidebar';
import { useMainWindowChrome, useNewWindowMenu } from './useMainWindowChrome';

const NO_PICKS: readonly string[] = [];

type Row = BoardRow | PrRowItem | TodoItem;
const NO_ROWS: Row[] = [];

const widthVar = (width: number | null) => (width == null ? undefined : `${width}px`);

export function App() {
  const { engine: engineBoard, board, ahead, loadError, loading } = useBoard();
  const devices = useDevices();
  const [deviceFilter, setDeviceFilter] = useState<DeviceFilter>([]);
  const deviceLanes = useDeviceLanes(devices, ahead);
  useObserve(engineBoard, devices);
  const prefs = useMainPrefs(board ? !!board.experimental?.boards : null);
  const { view, views, setView, age, setAge, lastLayout, canvasMode, setCanvasMode, boardsOn } = prefs;

  const [bayFilter, setBayFilter] = useState<readonly Filter[]>([]);
  const [facets, setFacets] = useState<Facets>({});
  const clearFilters = useCallback(() => {
    setBayFilter([]);
    setFacets({});
  }, []);
  const [query, setQuery] = useState('');
  const [selectedKey, setSelectedKey] = useState<string | null>(null);
  const [moving, setMoving] = useState<MovingSession | null>(null);
  const [savedViews, keepSaved] = useSavedViews();
  const sectionFolds = useSectionFolds(!!query);
  const groupPrefs = useGroupPrefs(!!query);
  const [showDonePrs, setShowDonePrs] = useState(false);
  const toasts = useToasts();
  const { setToast, track, report, setTodoUndo } = toasts;
  const { notices, setDismissed } = useShownNotices(board);
  const boardRead = !!board && !board.loading;
  const { settings, setSettings, openSettings, closeSettings } = useSettingsAt();

  const chrome = useMainWindowChrome(board, toasts);
  const { setOrchestratorAsk, usageOf, setUsageOf, setMeetingsOpen, previewFor, setPreviewFor, renaming, setRenaming, setSnoozing, setCleaning, openRepo, theme, logoStatus, pickTheme, openWindow } = chrome;
  const mergingDone = useMergeDone(true);
  const askingHelpers = useDoneHelpers();
  const doneHelpers = board ? { lanes: [...board.lanes, ...deviceLanes], ask: askingHelpers.ask } : undefined;
  const { zoom, reload } = useZoomReload(board, setToast);
  const markSeen = useCallback(
    (keys: string[]) => {
      seenAhead(keys).catch((e: unknown) => setToast(errorText(e)));
    },
    [setToast],
  );
  const now = useNow(15_000);
  const { boardRef, searchRef, findShown, openFind, setFindOpen } = useListFind({ query, view, loading, setPanelMax: prefs.setPanelMax, setPrPanelMax: prefs.setPrPanelMax });
  const gPending = useRef(false);

  const { setProject } = prefs;
  const pickProject = useCallback(
    (name: string) => {
      setProject(name);
      clearFilters();
      setSelectedKey(null);
    },
    [setProject, clearFilters],
  );

  const sessionPins = usePins(board?.pinned, setPinned, setToast);
  const lanePins = usePins(board?.pinnedWorktrees, setPinnedWorktrees, setToast);
  const prPins = usePins(board?.pinnedPrs, setPinnedPrs, setToast);
  const [openGroups, setOpenGroups] = useState<ReadonlySet<string>>(() => new Set());
  const [openPrGroups, setOpenPrGroups] = useState<ReadonlySet<string>>(() => new Set());
  const [openTodoGroups, setOpenTodoGroups] = useState<ReadonlySet<string>>(() => new Set());
  const [openScheduleGroups, setOpenScheduleGroups] = useState<ReadonlySet<string>>(() => new Set());

  const ageMs = AGES.find((a) => a.id === age)?.ms ?? 0;
  const cutoff = ageMs > 0 ? now - ageMs : 0;
  const since = (AGES.find((a) => a.id === age)?.title ?? '').replace(/^Active /, '');

  const todoStore = useTodoStore(board, setToast);
  const [showDoneTodos, setShowDoneTodos] = useState(false);
  const [showArchivedTodos, setShowArchivedTodos] = useState(false);
  const [openedColumns, setOpenedColumns] = useState<ReadonlySet<string>>(() => new Set());
  const boardsProject = currentProject(prefs.project, projectsOf(board?.projects ?? [], deviceLanes), loading);
  const boards = useBoards(boardsProject);
  const shownBoard = boards.board;
  const columnOpen = useCallback((c: KanbanColumn) => columnShown(c, openedColumns.has(`${shownBoard?.id}:${c.id}`)), [openedColumns, shownBoard?.id]);
  const toggleColumn = (c: { id: string }) =>
    setOpenedColumns((o) => {
      const key = `${shownBoard?.id}:${c.id}`;
      const next = new Set(o);
      if (!next.delete(key)) next.add(key);
      return next;
    });

  const textSearch = useTextSearch(query, { ready: !!board, devices: deviceLanes.length > 0 });
  const neededArchivedKeys = useMemo(() => neededArchivedKeysOf(board, shownBoard, selectedKey), [board, shownBoard, selectedKey]);
  const archivedState = useArchivedSessions({
    board,
    project: boardsProject,
    open: !sectionFolds.isFolded('archived') || !!query,
    query,
    said: textSearch.said,
    facets,
    neededKeys: neededArchivedKeys,
  });

  const lists = useBoardLists({
    board,
    deviceLanes,
    devices,
    deviceFilter,
    project: prefs.project,
    loading,
    cutoff,
    since,
    now,
    query,
    said: textSearch.said,
    filter: bayFilter,
    sessionPins,
    helpersShown: prefs.helpersShown,
    lanePins,
    prPins,
    sessionSort: prefs.sessionSort,
    sessionStarted: prefs.sessionStarted,
    sessionGroup: prefs.sessionGroup,
    groupOrders: groupPrefs.orders,
    groupCollapsed: groupPrefs.isCollapsed,
    openGroups,
    prGroup: prefs.prGroup,
    openPrGroups,
    todoGroup: prefs.todoGroup,
    openTodoGroups,
    prSort: prefs.prSort,
    prTab: prefs.prTab,
    todoSort: prefs.todoSort,
    showArchived: sectionFolds.showArchived,
    archived: archivedState,
    sectionFolded: sectionFolds.isFolded,
    showDonePrs,
    todos: todoStore.todos,
    labels: todoStore.labels,
    facets,
    showDoneTodos,
    showArchivedTodos,
    shownBoard,
    columnOpen,
  });
  const { current, projects, lanes, homes, allHomes, laneById } = lists;

  const { unfold: unfoldSection } = sectionFolds;
  const unfoldSessionRow = useCallback(
    (key: string) => {
      const sec = sectionOfRow(key, lists.sessionParts);
      if (sec) unfoldSection(sec);
      const grp = groupOfRow(key, lists.groupedSecs);
      if (grp) groupPrefs.uncollapse('sessions', grp.fold);
      return !!(sec || grp);
    },
    [lists.sessionParts, lists.groupedSecs, unfoldSection, groupPrefs],
  );
  const freeOrchestrators = useMemo(() => freeScopes(current, board?.projects, board?.schedules), [current, board?.projects, board?.schedules]);
  const projectNow = useLatest(current);
  const newSession = useCallback(
    (at: { laneId: string | null; todo?: string | null; todos?: string[]; prompt?: string }) => {
      const laneId = at.laneId && shortOf(at.laneId) ? null : at.laneId;
      void showQuick({ ...at, laneId, project: projectNow.current, opener: windowLabel() });
    },
    [projectNow],
  );

  const mainCanvas = useMainCanvas({ board, loading, now, prefs, lists, boards, todoStore, query, said: textSearch.said, bayFilter, since, facets, setToast });
  const { boardProject, entities: canvasEntities, canvas, applyBoard, focusIds: focusCanvasIds, keys: canvasKeys, setSelection: setCanvasSelection, sel: canvasSel, selCtrl: canvasSelCtrl, setFit: setCanvasFit, lane: canvasLane, showOnCanvas, barLayout: boardBarLayout, canvasFacetOptions, hasSpatial } = mainCanvas;
  const boardEdits = useBoardEdits({ boards, applyBoard, boardsOn, view, setView, lastLayout, current, projects, pickProject, setSelectedKey, setToast, board, rawLanes: lists.rawLanes, projectLanes: lists.projectLanes, todoStore, member: lists.member, allSubjects: lists.allSubjects, now });
  const onDesktop = menus.useDesktopPins();
  const keptSessions = useKeptSessions();

  const visible = loading ? NO_ROWS : view === 'sessions' ? lists.sessionRows : view === 'prs' ? lists.prVisible : view === 'todo' ? lists.todoVisible : view === 'kanban' ? lists.kanbanVisible : NO_ROWS;
  const prsComing = boardRead && view === 'prs' && lists.prRows.length === 0 && lists.githubPrs === 'coming';
  const reading = loading || prsComing;
  const [, selectedSessionKey] = selectedKey?.split('::') ?? [];
  const held = view === 'sessions' && moving && moving.from.session.key === selectedSessionKey ? moving.from : undefined;
  const chosenLane = useMemo(() => {
    const lane = view === 'sessions' && selectedKey && !selectedKey.includes('::') ? laneById.get(selectedKey) : undefined;
    return lane ? headItem(lane) : undefined;
  }, [view, selectedKey, laneById]);
  const [pendingKanbanNonAgent, setPendingKanbanNonAgent] = useState<string | null>(null);
  const activeSessions = useMemo(() => activeSessionRows(lists.sessionParts), [lists.sessionParts]);
  const archivedSelected = view === 'sessions' && sectionFolds.showArchived && selectedSessionKey ? archivedState.byKey.get(selectedSessionKey) : undefined;
  const selected = selectedRow(view, selectedKey, visible, {
    todoItems: lists.todoItems,
    prRows: lists.prRows,
    held,
    activeSessions,
    archivedSelected,
    chosenLane,
    preferNonAgent: view === 'kanban' && !!shownBoard && pendingKanbanNonAgent === shownBoard.id,
  });
  useEffect(() => {
    const top = selected?.key;
    if (selectedKey === null && top !== undefined) setSelectedKey((k) => k ?? top);
  }, [selectedKey, selected?.key]);
  const selectedLane = selected?.lane ?? null;
  const { findIn, setRevealFind } = useRevealFind({ selectedSessionKey, query, saidOf: lists.saidOf });
  const todoRuns = useMemo(
    () => (view === 'kanban' || prefs.todoGroup !== 'none' ? [] : lists.todoSecs.filter((s) => s.id !== 'done' && s.id !== 'archived' && statusSection(s.id)).map((s) => s.rows)),
    [view, lists.todoSecs, prefs.todoGroup],
  );

  // Shared ref synced to `useMainReveal`'s latest handler once `focusLane` and `takeLink` exist.
  const reveal = useRef<(r: Reveal) => void>(() => {});
  const { showTerminal } = useShownTerminal({ board, reveal, setToast });
  const { open, openRow, approve, approveAll, copy, move, setArchived } = useMainBasicActions({
    visible,
    selected,
    setSelectedKey,
    setView,
    markSeen,
    newSession,
    report,
    setToast,
    track,
    setArchivedUndo: toasts.setArchived,
    reveal,
  });

  const todoView = useTodoView({
    store: todoStore,
    selected,
    setSelectedKey,
    visible,
    todoVisible: view === 'kanban' ? lists.kanbanVisible : lists.todoVisible,
    todoSecs: lists.todoSecs,
    ordered: todoRuns,
    current,
    projects,
    lanes,
    laneById,
    lanePins,
    selectedLane,
    labelPicks: facets.labels ?? NO_PICKS,
    unpickLabel: (id) => setFacets((f) => ({ ...f, labels: (f.labels ?? []).filter((x) => x !== id) })),
    setShowDoneTodos,
    setShowArchivedTodos,
    report,
    setToast,
    setTodoUndo,
    newSession,
    open,
    pickProject,
    setView,
    listsTodos: view === 'todo' || view === 'kanban',
    clearFilters,
    setQuery,
    onDesktop,
    boardItems: boardEdits.boardItems,
  });

  const composerColumn = useMemo(() => {
    const fresh = { card: 'todo:', ref: 'todo' as const, title: '', activity: now, stage: 'todo' as const, statuses: [], labels: (facets.labels ?? []).slice(0, 1), repos: [], accounts: [] };
    return shownBoard ? columnOf(fresh, columnsOf(shownBoard), undefined, now) : null;
  }, [shownBoard, facets.labels, now]);
  const todoProject = view === 'kanban' ? boardProject : current;
  const todoComposer = (
    <TodoComposer
      ref={todoView.composerRef}
      value={todoView.composer.text}
      onChange={(text) => todoView.setComposer((c) => ({ ...c, text }))}
      context={todoView.composer.context}
      onClearContext={() => todoView.setComposer((c) => ({ ...c, context: null }))}
      onCreate={(title) => {
        const id = todoView.createTodo(title, todoView.composer.context, todoProject);
        if (view === 'kanban' && shownBoard && !takesAll(shownBoard.rule)) void applyBoard({ op: 'add', id: shownBoard.id, cards: [`todo:${id}`] });
      }}
      where={current !== ALL_PROJECTS ? null : todoProject !== ALL_PROJECTS ? todoProject : todoView.composer.context?.worktree ? (laneById.get(todoView.composer.context.worktree)?.project ?? null) : 'no project'}
    />
  );

  const [drill, setDrill] = useState<Drill | null>(null);
  const pressRow = (key: string, how: SelectHow) => {
    if (how === 'one' && drill?.from === key) setDrill(null);
  };
  const schedView = useSchedulesView({
    view,
    board,
    current,
    query,
    homes,
    allHomes,
    selectedLane,
    scheduleSort: prefs.scheduleSort,
    scheduleGroup: prefs.scheduleGroup,
    groupOrder: prefs.scheduleGroup === 'none' ? undefined : groupPrefs.orders[prefs.scheduleGroup],
    openScheduleGroups,
    report,
    setToast,
    open,
  });
  const scheduleFrom = schedView.selectedHarness ?? schedView.selectedSchedule;
  const panelFrom =
    view === 'schedules'
      ? scheduleFrom
        ? `schedule:${schedView.selectedHarness?.key ?? schedView.selectedSchedule?.id}${schedView.scheduleSessionShown ? `/${schedView.scheduleSessionShown.session.key}` : ''}`
        : null
      : view !== 'canvas' && todoView.pickedRows.length === 0
        ? (selected?.key ?? null)
        : null;
  useEffect(() => {
    if (drill && drill.from !== panelFrom) setDrill(null);
  }, [drill, panelFrom]);

  const startLaneId = useMemo(() => {
    if (view === 'canvas') return canvasLane;
    if (view === 'schedules') return schedView.scheduleRow?.lane.id ?? null;
    if (!selected) return null;
    if (selected.lane) return selected.lane.id;
    if (selected.kind !== 'pr') return null;
    return lanes.find((l) => !l.device && l.repoSlug === selected.pr.repoSlug && l.origin === 'main')?.id ?? null;
  }, [selected, lanes, view, canvasLane, schedView.scheduleRow?.lane.id]);

  useEffect(() => {
    const base = WINDOW_PROJECT ? `Codealong · ${current}` : 'Codealong';
    document.title = lists.counts.needs > 0 ? `${base} · ${lists.counts.needs} need you` : base;
  }, [lists.counts.needs, current]);

  useEffect(() => {
    const key = selected?.key;
    if (key !== undefined) document.getElementById(domIdOf(key))?.scrollIntoView({ block: 'nearest' });
  }, [selected?.key]);

  const [boxFocus, setBoxFocus] = useState<string | null>(null);
  const queue = useWaitingQueue<SessionItem, boolean>({
    waiting: lists.waitingRows,
    reads: inOrder(SESSION_READS, queueKinds(board?.queue?.order)),
    shown: view === 'sessions' && selected?.kind === 'agent' ? queueShown(selected.session) : null,
    show: (row, box = true) => {
      unfoldSessionRow(row.key);
      if (box) setBoxFocus(row.key);
      setSelectedKey(row.key);
    },
    markSeen: (key) => markSeen([key]),
    leftStays: true,
  });
  const viewQueues = useViewQueues<SessionItem>({
    view,
    selected,
    board,
    project: current,
    now,
    prListed: lists.prVisible,
    todoListed: lists.todoVisible,
    kanbanListed: lists.kanbanVisible,
    sessions: {
      waiting: lists.waitingRows,
      reads: inOrder(SESSION_READS, queueKinds(board?.queue?.order)),
      queue,
      show: (row) => {
        unpick.current();
        unfoldSessionRow(row.key);
        setBoxFocus(row.key);
        setSelectedKey(row.key);
      },
    },
    setView,
    select: (key) => {
      unpick.current();
      setSelectedKey(key);
    },
  });
  const stepView = useLatest(viewQueues.step);
  const leftAndOn = (s: Session, done: menus.Left) => void queue.left(s.key, done, !!document.activeElement?.closest('.ca-sessinsp .ca-composer'));
  useEffect(() => {
    const key = selected?.key;
    setBoxFocus((box) => (box && key !== box ? null : box));
  }, [selected?.key]);

  const { newShown, setNewShown, sendNew, placeNew, openNew } = useNewSession({ selectedKey, board, deviceLanes, reveal, setBoxFocus, setToast });
  const listRef = useRef<HTMLDivElement>(null);
  const focusBox = () => window.setTimeout(() => focusAtEnd('.ca-sessinsp .ca-composer textarea'));

  const shownSession = shownSessionOf(view, { scheduleSession: schedView.scheduleSessionShown?.session.key ?? null, drilled: !!drill, selected, canvasSel });
  const terminalAt = useMemo(() => {
    const home = shownSession ? (homes.get(shownSession) ?? allHomes.get(shownSession)) : selected?.kind === 'agent' ? selected : undefined;
    if (home) return { lane: home.lane, session: home.session };
    const lane = startLaneId ? laneById.get(startLaneId) : undefined;
    return lane ? { lane, session: null } : null;
  }, [shownSession, homes, allHomes, selected, startLaneId, laneById]);
  const { history: sessionHistory, travel, historyTitle } = useBoardHistory({
    storageKey: HISTORY_KEY,
    view,
    shownBoard,
    boardBarLayout,
    shownSession,
    selected,
    selectedKey,
    pendingKanbanNonAgent,
    setPendingKanbanNonAgent,
    kanbanVisible: lists.kanbanVisible,
    boardsOn,
    allBoards: boards.all,
    current,
    cutoff,
    pinnedKeys: sessionPins.set,
    showArchived: sectionFolds.showArchived,
    activeSessions,
    archivedItems: lists.archivedItems,
    homeOf: (key) => homes.get(key) ?? allHomes.get(key),
    pickProject,
    pickBoard: boards.pick,
    setView,
    setCanvasMode,
    setSelectedKey,
    clearDrill: () => setDrill(null),
    setCanvasSelection,
    focusCanvas: (id) => focusCanvasIds([id]),
    clearCanvasSelection: () => {
      mainCanvas.setFocus(null);
      canvasSelCtrl.current?.clear();
    },
    unfoldSessionRow,
    revealSession: (laneId, key) => reveal.current({ kind: 'session', laneId, key }),
    sayQueue: queue.say,
    setBoxFocus,
  });

  const picks = useListPicks({
    view,
    loading,
    selected,
    setSelectedKey,
    sessionRows: lists.sessionRows,
    kanbanRows: lists.kanbanVisible,
    prVisible: lists.prVisible,
    showArchived: sectionFolds.showArchived,
    report,
    setToast,
    sessionPins,
    lanePins,
    prPins,
    archive: setArchived,
    undoArchive: toasts.setArchived,
    approve: approveAll,
    cleanUp: setCleaning,
    boardItems: boardEdits.boardItems,
    labels: todoStore.labels,
    doneHelpers,
  });
  const unpick = useLatest(() => {
    picks.sessions.clear();
    picks.worktrees.clear();
    picks.prs.clear();
    todoView.clearPick();
  });

  const mainActs = useMainActions({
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
    boardItems: boardEdits.boardItems,
    facets,
    setFacets,
    focusBox,
    setRenaming,
    setPreviewFor,
    openSettings,
    setCleaning,
  });

  const kanbanKeys = useLatest((e: KeyboardEvent): boolean => {
    const reorder = view === 'kanban' ? reorderKey(e) : 0;
    if (reorder) {
      const col = lists.kanbanCols.find((c) => c.cards.some((x) => x.key === selected?.key));
      const at = col?.cards.findIndex((x) => x.key === selected?.key) ?? -1;
      if (!col || at < 0 || col.column?.sort !== 'hand' || todoView.pickedKeys.size > 0) return false;
      e.preventDefault();
      mainActs.kanbanActs.order(col.cards[at], col.id, reorder < 0 ? at - 1 : at + 2);
      return true;
    }
    const dir = ({ ArrowUp: 'up', ArrowDown: 'down', ArrowLeft: 'left', ArrowRight: 'right' } as const)[e.key as 'ArrowUp'];
    if (view !== 'kanban' || !dir || !bare(e)) return false;
    e.preventDefault();
    const to = kanbanStep(lists.kanbanCols, selected?.key ?? null, dir, columnOpen);
    if (to) {
      todoView.clearPick();
      setSelectedKey(to);
    }
    return true;
  });

  const prMenus = usePrMenus({
    board,
    lanes,
    report,
    setToast,
    track,
    approve,
    view,
    selectPr: (r) => picks.prs.select(r, 'one'),
    prPins,
    onDesktop,
    boardItems: boardEdits.boardItems,
    prRowOf: lists.prRowOf,
    focusLane: mainActs.focusLane,
  });

  useBoardAsks({ deviceLanes, deviceFilter, shown: shownBoard, canvas, apply: boards.apply });

  const { barPlace, pickBarPlace } = useBarPlace(setToast);
  const takeLink = useRevealAsks({ board, devices, deviceLanes, reveal, setToast, todoStore });
  const { reveal: mainReveal } = useMainReveal({
    board,
    deviceLanes,
    loading,
    prefs,
    lists,
    archivedByKey: archivedState.byKey,
    seedArchived: archivedState.seed,
    boards,
    schedView,
    todoStore,
    todoView,
    groupPrefs,
    sessionPins,
    prPins,
    selectedKey,
    setSelectedKey,
    visible,
    setDeviceFilter,
    setQuery,
    clearFilters,
    setDrill,
    setSnoozing,
    setRevealFind,
    setShowArchived: sectionFolds.setShowArchived,
    setShowDonePrs,
    setOpenGroups,
    setOpenPrGroups,
    setOpenTodoGroups,
    pickProject,
    focusCanvasIds,
    unfoldSessionRow,
    openNew,
    showTerminal,
    focusLane: mainActs.focusLane,
    setToast,
    takeLink,
  });
  reveal.current = mainReveal.current;

  const canvasPick = view === 'canvas' ? canvasPicked(mainCanvas.selection, canvasEntities, lists.todoItems, lists.prRowOf, board?.schedules ?? []) : null;

  useMainKeys({
    view,
    views,
    settings: settings ?? usageOf,
    previewFor,
    renaming,
    panelMax: prefs.panelMax,
    selected: view === 'schedules' ? schedView.scheduleRow : selected,
    visible,
    pickedRows: todoView.pickedRows,
    listPicks: picks.keys ?? (view === 'canvas' ? canvasBatchKeys(canvasPick, picks.batch, canvasSelCtrl) : view === 'todo' || view === 'kanban' ? { count: todoView.pickedRows.length, step: () => {}, all: todoView.pickAll, clear: todoView.clearPick, actions: () => null } : null),
    selectedLane: view === 'schedules' ? (schedView.scheduleRow?.lane ?? null) : selectedLane,
    startLaneId,
    terminalAt,
    projects,
    pinnedRows: lists.pinnedRows,
    orderedLanes: mainActs.orderedLanes,
    pinnedPrRows: lists.pinnedPrRows,
    sessionPins,
    prPins,
    searchRef,
    listRef,
    canvasKeys,
    kanbanKeys,
    gPending,
    todoKeys: todoView.todoKeys,
    travel,
    actionsRef: mainActs.actionsRef,
    openSettings,
    runQueue: queue.run,
    stepView,
    toggleSidebar: prefs.toggleSidebar,
    pickProject,
    startForTodos: todoView.startForTodos,
    startForTodo: todoView.startForTodo,
    newSession,
    openFind,
    setQuery,
    setCanvasFit,
    openRow,
    setView,
    togglePanelMax: prefs.togglePanelMax,
    togglePrPanelMax: prefs.togglePrPanelMax,
    movePinnedSession: mainActs.movePinnedSession,
    moveGroupLane: mainActs.moveGroupLane,
    move,
    focusBox,
    open,
    copy,
    say: setToast,
    markSeen,
    setSelectedKey,
    zoom,
    reload,
  });

  const toggleBay = (f: Filter) => {
    setBayFilter((fs) => (fs.includes(f) ? fs.filter((x) => x !== f) : [...fs, f]));
    if (view === 'canvas' && !bayFilter.includes(f)) setCanvasFit((n) => n + 1);
  };
  const toggleFacet = (id: FacetId, pick: string) => {
    const adding = !(facets[id] ?? NO_PICKS).includes(pick);
    setFacets((f) => togglePick(f, id, pick));
    if (view === 'canvas' && adding) setCanvasFit((n) => n + 1);
  };
  const toggleDevice = (id: string) => setDeviceFilter((d) => (d.includes(id) ? d.filter((x) => x !== id) : [...d, id]));
  useNewWindowMenu(current, openWindow);
  const switcherWindow = (name: string) => openWindow(name, name === current);
  const { editConfig, startSignIn, turnOffTraining, resetLimits } = accountActsOf({ setToast, track });

  const { openCard, cardMenu, multiCardMenu } = cardActsOf({
    canvasEntities,
    todoItems: lists.todoItems,
    open,
    openRow,
    setToast,
    laneMenuSpec: mainActs.laneMenuSpec,
    sessionMenuSpec: mainActs.sessionMenuSpec,
    todoMenuSpec: todoView.todoMenuSpec,
    prMenuSpec: prMenus.prMenuSpec,
    prRowOf: lists.prRowOf,
    sessionsMenuSpec: picks.batch.sessionsMenuSpec,
    lanesMenuSpec: picks.batch.lanesMenuSpec,
    prsMenuSpec: picks.batch.prsMenuSpec,
    todosMenuSpec: todoView.pickMenuSpec,
    showTodo: todoView.showTodo,
  });

  const showLaneFromPanel = (lane: Lane) => {
    if (hasSpatial('worktree', lane.id)) focusCanvasIds([refId('worktree', lane.id)]);
    else mainActs.focusLane(lane);
  };
  const showSessionFromPanel = (lane: Lane, session: Session) => {
    if (hasSpatial('session', session.key)) focusCanvasIds([refId('session', session.key)]);
    else reveal.current({ kind: 'session', laneId: lane.id, key: session.key });
  };
  const showTodoFromPanel = (t: Todo) => {
    if (hasSpatial('todo', t.id)) focusCanvasIds([refId('todo', t.id)]);
    else {
      setDrill(null);
      todoView.showTodo(t);
    }
  };

  const toggleIn = (set: Dispatch<SetStateAction<ReadonlySet<string>>>) => (key: string) =>
    set((o) => {
      const next = new Set(o);
      if (!next.delete(key)) next.add(key);
      return next;
    });
  const repoMenu = (_key: string, repo: RepoName) => void showContextMenu(menus.repoMenu(repo, { report })).catch((e: unknown) => setToast(String(e)));
  const groupsHas: GroupsHas = { focusLane: mainActs.focusLane, picks, pressRow, setSelectedKey, open, repoMenu, laneMenu: mainActs.laneMenu, lanePrMenu: prMenus.lanePrMenu, showPrOf: mainActs.showPrOf, openLanePr: mainActs.openLanePr };
  const groupActs = viewGroupActs(groupsHas, 'sessions', true, prefs.sessionGroup, lists.groupedSecs, groupPrefs, toggleIn(setOpenGroups));
  const prGroupActs = viewGroupActs(groupsHas, 'prs', false, prefs.prGroup, lists.groupedPrs, groupPrefs, toggleIn(setOpenPrGroups));
  const todoGroupActs = viewGroupActs(groupsHas, 'todo', false, prefs.todoGroup, lists.groupedTodos, groupPrefs, toggleIn(setOpenTodoGroups));
  const scheduleGroupActs = viewGroupActs(groupsHas, 'schedules', false, prefs.scheduleGroup, schedView.scheduleListed.grouped, groupPrefs, toggleIn(setOpenScheduleGroups));

  const boardless = (view === 'kanban' || view === 'canvas') && !shownBoard;
  const boardHidden = (view === 'kanban' || view === 'canvas') && prefs.boardPanelHidden;
  const panelKind = panelKindOf(view, { boardless, boardPanelHidden: prefs.boardPanelHidden, scheduleSession: !!schedView.scheduleSessionShown, canvasKind: canvasPanelKind(canvasPick), selectedKind: picks.sessions.rows.length > 0 ? 'agent' : selected?.kind });
  const panelWidth = { pr: prefs.prPanelWidth, todo: prefs.todoPanelWidth, session: prefs.sessionPanelWidth, schedule: prefs.schedulePanelWidth, lane: prefs.inspectorWidth };
  const setPanelWidth = { pr: prefs.setPrPanelWidth, todo: prefs.setTodoPanelWidth, session: prefs.setSessionPanelWidth, schedule: prefs.setSchedulePanelWidth, lane: prefs.setInspectorWidth };
  const maxed = panelMaxed(view, panelKind, { panelMax: prefs.panelMax, prPanelMax: prefs.prPanelMax, pickedSessions: picks.sessions.rows.length, pickedPrs: picks.prs.rows.length, selectedKind: selected?.kind });
  const previewLane = previewFor ? board?.lanes.find((l) => l.id === previewFor) : undefined;
  const renamed = useMemo(() => homeOf(board?.lanes ?? [], renaming), [renaming, board]);

  const sidebar = useMainSidebar({
    prefs,
    lists,
    boards,
    canvas,
    schedView,
    todoStore,
    canvasFacetOptions,
    facets,
    setFacets,
    devices,
    deviceFilter,
    setDeviceFilter,
    toggleDevice,
    bayFilter,
    setBayFilter,
    toggleBay,
    pickProject,
    savedViews,
    keepSaved,
    setToast,
  });
  const filterChips = <FilterChips filters={sidebar.listFilters} onClearAll={sidebar.clearListFilters} />;

  usePrLinks(
    board?.prs,
    lists.rawLanes,
    {
      report,
      showPr: (pr, tab) => reveal.current({ kind: 'pr', key: pr.key, tab: tab ?? undefined }),
      followPr: (pr, tab) => {
        if (tab) showPrTab(pr.key, tab);
        mainActs.showPrOf(pr);
      },
      showSession: (lane, session) => reveal.current({ kind: 'session', laneId: lane.id, key: session.key }),
      showTodo: (todo) => reveal.current({ kind: 'todo', id: todo.id }),
      openSession: (lane, session) => open(lane, session.openTarget),
      sessionMenu: (lane, s) => mainActs.sessionMenu(lane, s, 'worktree'),
      prMenu: (url, pr) => {
        if (pr) prMenus.prMenu(lists.prRowOf(pr));
        else void showContextMenu(menus.prMenu({ url, number: prRefOf(url)?.number ?? 0 }, { report })).catch((e: unknown) => setToast(String(e)));
      },
    },
    board,
    deviceLanes,
  );

  const renderSchedulePanel = (item: ScheduleItem | null) => (
    <SchedulePanel
      item={item}
      now={now}
      sessionOf={(key) => homes.get(key) ?? allHomes.get(key) ?? null}
      onShowSession={showSessionFromPanel}
      onRun={() => item && schedView.runSchedule(item)}
      onPause={(paused) => item && schedView.pauseSchedule(item, paused)}
      onEdit={() => item && schedView.setScheduleEdit(scheduleOf(item))}
      onMenu={(at) => item && schedView.scheduleMenu(item, at)}
    />
  );

  const page = (
    <div className="ca-win ca-win--app">
      <MainBar
        board={board}
        now={now}
        sideCollapsed={prefs.sideCollapsed}
        onToggleSidebar={prefs.toggleSidebar}
        history={sessionHistory}
        historyTitle={historyTitle}
        onTravel={(dir) => travel.current(dir, false)}
        switcher={<ProjectSwitcher logoStatus={logoStatus} projects={projects} current={current} total={lists.totalLanes} actions={lists.actions} onPick={pickProject} onOpenWindow={switcherWindow} onAddProject={() => openSettings('projects', NEW_PROJECT)} onEditProjects={() => openSettings('projects')} />}
        onQuick={() => newSession({ laneId: startLaneId })}
        onShowListening={(l) => reveal.current({ kind: 'session', laneId: l.laneId, key: l.key })}
        onListen={() => void showQuick({ listen: true, project: projectNow.current, opener: windowLabel() })}
        onMeetings={() => setMeetingsOpen(true)}
        barPlace={barPlace}
        onBarPlace={pickBarPlace}
        pickedTodos={todoView.pickedRows.length}
        todoSelected={selected?.kind === 'todo'}
        onNew={() => (todoView.pickedRows.length > 0 ? todoView.startForTodos(todoView.pickedRows) : selected?.kind === 'todo' ? todoView.startForTodo(selected) : newSession({ laneId: startLaneId }))}
        onImprove={() => void showQuick({ improve: true, project: projectNow.current, opener: windowLabel() })}
      />
      <div
        className={cx('ca-win-body', prefs.sideCollapsed && 'is-railed', panelKind === 'pr' && 'is-prs', panelKind === 'todo' && 'is-todo', panelKind === 'schedule' && 'is-schedule', panelKind === 'session' && 'is-session', maxed && 'is-panel-max', view === 'canvas' && 'is-canvas', boardHidden && 'is-panel-hidden', boardless && 'is-boardless', reading && 'is-loading')}
        style={{ '--sidebar-w': widthVar(prefs.sidebarWidth), '--panel-w': widthVar(panelKind ? panelWidth[panelKind] : null) } as CSSProperties}
      >
        <Sidebar
          collapsed={prefs.sideCollapsed}
          onExpand={prefs.toggleSidebar}
          now={now}
          views={sidebar.sideViews}
          view={view === 'kanban' || view === 'canvas' ? 'board' : view}
          onView={(id) => setView(id === 'board' ? lastLayout : (id as View))}
          boards={sidebar.sideBoards}
          board={shownBoard?.id ?? null}
          onBoard={(id) => (id ? boardEdits.showBoard(id) : setView(lastLayout))}
          onBoardMenu={(id) => boardEdits.boardMenu(id === null ? null : (boards.boards.find((b) => b.id === id) ?? null))}
          onNewBoard={() => boardEdits.setBoardEdit({ board: null })}
          devices={devices}
          deviceFilter={deviceFilter}
          onDevice={toggleDevice}
          onClearDevices={() => setDeviceFilter([])}
          deviceNeeds={lists.deviceNeeds}
          deviceWorking={lists.deviceWorking}
          ages={AGES}
          age={age}
          ageApplies={sidebar.ageApplies}
          onAge={(id) => setAge(id as Age)}
          statuses={sidebar.sideStatuses}
          filter={bayFilter}
          onFilter={toggleBay}
          onClearFilters={() => setBayFilter([])}
          facets={sidebar.sideFacets}
          onFacet={toggleFacet}
          onClearFacet={(id) => setFacets((f) => ({ ...f, [id]: [] }))}
          saved={savedViews}
          savedOn={sidebar.savedOn}
          onApplySaved={sidebar.applySaved}
          onSavedMenu={sidebar.savedMenu}
          suggestion={sidebar.viewSuggestion}
          onSave={(name) => keepSaved([...savedViews, { id: newSavedId(), name, ...sidebar.viewNow }])}
          filters={sidebar.sideFilters}
          onSettings={() => openSettings()}
          onAnalytics={() => setUsageOf({ account: null })}
          onGitHub={openRepo}
          loading={loading}
          foot={
            <div className="ca-side-foot">
              <Button variant="ghost" size="sm" icon="settings" className="ca-side-config" aria-label="Settings" title={keysIn('Settings (⌘,)')} onClick={() => openSettings()} />
              <Button variant="ghost" size="sm" icon="chart-bar" className="ca-side-analytics" aria-label="Analytics" title={analyticsTitle()} onClick={() => setUsageOf({ account: null })} />
              <Button variant="ghost" size="sm" icon="brand-github" className="ca-side-github" aria-label="Codealong on GitHub" title="Codealong on GitHub" onClick={openRepo} />
              <ThemeSwitch theme={theme} onPick={pickTheme} />
            </div>
          }
        />
        {prefs.sideCollapsed ? <span aria-hidden="true" /> : <Resizer panel="before" cssVar="--sidebar-w" onResize={prefs.setSidebarWidth} />}
        <MainBoardList
          boardRef={boardRef}
          listRef={listRef}
          searchRef={searchRef}
          prefs={prefs}
          lists={lists}
          archivedState={archivedState}
          boards={boards}
          boardEdits={boardEdits}
          mainCanvas={mainCanvas}
          todoStore={todoStore}
          todoView={todoView}
          schedView={schedView}
          prMenus={prMenus}
          picks={picks}
          mainActs={mainActs}
          sectionFolds={sectionFolds}
          sessionPins={sessionPins}
          prPins={prPins}
          maxed={maxed}
          loading={loading}
          reading={reading}
          prsComing={prsComing}
          loadError={loadError}
          board={board}
          devices={devices}
          now={now}
          theme={theme}
          cutoff={cutoff}
          query={query}
          setQuery={setQuery}
          findShown={findShown}
          setFindOpen={setFindOpen}
          textSearchBuilding={textSearch.building}
          bayFilter={bayFilter}
          facets={facets}
          setFacets={setFacets}
          filterChips={filterChips}
          selected={selected}
          setSelectedKey={setSelectedKey}
          pressRow={pressRow}
          open={open}
          openRow={openRow}
          setToast={setToast}
          setTodoUndo={setTodoUndo}
          reveal={reveal}
          openCard={openCard}
          cardMenu={cardMenu}
          multiCardMenu={multiCardMenu}
          columnOpen={columnOpen}
          toggleColumn={toggleColumn}
          composerColumn={composerColumn}
          todoComposer={todoComposer}
          freeOrchestrators={freeOrchestrators}
          setOrchestratorAsk={setOrchestratorAsk}
          groupActs={groupActs}
          prGroupActs={prGroupActs}
          todoGroupActs={todoGroupActs}
          scheduleGroupActs={scheduleGroupActs}
          focusBox={focusBox}
          drill={drill}
          setDrill={setDrill}
          showSessionFromPanel={showSessionFromPanel}
          showDonePrs={showDonePrs}
          setShowDonePrs={setShowDonePrs}
          showDoneTodos={showDoneTodos}
          setShowDoneTodos={setShowDoneTodos}
          showArchivedTodos={showArchivedTodos}
          setShowArchivedTodos={setShowArchivedTodos}
        />
        {panelKind && !reading && <Resizer panel="after" cssVar="--panel-w" onResize={setPanelWidth[panelKind]} />}
        {!reading && !boardless && !boardHidden && (
          <MainPanel
            view={view}
            selected={selected}
            findIn={findIn}
            selectedLane={selectedLane}
            canvasPicked={canvasPick}
            canvasSelectionControl={canvasSelCtrl}
            board={board}
            now={now}
            loading={loading}
            laneById={laneById}
            homes={homes}
            devices={devices}
            projectTodos={lists.projectTodos}
            todoStore={todoStore}
            todoLinks={lists.todoLinks}
            todosFor={lists.todosFor}
            prRowOf={lists.prRowOf}
            pickedRows={todoView.pickedRows}
            picks={picks}
            todo={{
              startForTodo: todoView.startForTodo,
              startForTodos: todoView.startForTodos,
              todoMenu: todoView.todoMenu,
              todoLinkMenu: todoView.todoLinkMenu,
              todoMoreMenu: todoView.todoMoreMenu,
              labelMenu: todoView.labelMenu,
              projectsForTodos: todoView.projectsForTodos,
              duePick: todoView.duePick,
              duePicked: todoView.duePicked,
              selectTodoRow: todoView.selectTodoRow,
              pickMenu: todoView.pickMenu,
              todoEdit: todoView.todoEdit,
              pickDueHere: todoView.pickDueHere,
            }}
            drill={drill}
            setDrill={setDrill}
            queue={queue}
            views={viewQueues}
            boxFocus={boxFocus}
            panelMax={prefs.panelMax}
            togglePanelMax={prefs.togglePanelMax}
            prPanelMax={prefs.prPanelMax}
            togglePrPanelMax={prefs.togglePrPanelMax}
            actionsRef={mainActs.actionsRef}
            open={open}
            newSession={newSession}
            newSessionPanel={
              newShown && (
                <NewSessionPanel
                  key={newShown.opened}
                  draft={newShown.draft}
                  lane={[...(board?.lanes ?? []), ...deviceLanes].find((l) => l.id === newShown.draft.spec.laneId) ?? null}
                  sending={newShown.sending}
                  error={newShown.error}
                  started={!!newShown.started}
                  onSend={sendNew(newShown)}
                  onPlace={placeNew(newShown)}
                  onClose={() => setNewShown(null)}
                />
              )
            }
            showLaneFromPanel={showLaneFromPanel}
            showSessionFromPanel={showSessionFromPanel}
            showTodoFromPanel={showTodoFromPanel}
            laneMenu={mainActs.laneMenu}
            sessionMenu={mainActs.sessionMenu}
            sessionMenuSpec={mainActs.sessionMenuSpec}
            lanePrMenu={prMenus.lanePrMenu}
            showPr={mainActs.showPrOf}
            prMenu={prMenus.prMenu}
            prChipMenu={prMenus.prChipMenu}
            reviewMenuFrom={prMenus.reviewMenuFrom}
            reviewedPr={prMenus.reviewedPr}
            setPreviewFor={setPreviewFor}
            setToast={setToast}
            report={report}
            showSchedule={(id) => reveal.current({ kind: 'schedule', id })}
            boardSchedulePanel={renderSchedulePanel}
            onShowBoardSchedule={(id) => {
              prefs.setBoardPanelHidden(false);
              const hubId = `schedule:${id}`;
              if (canvasMode === 'working-set' && canvasSelCtrl.current?.has(hubId)) focusCanvasIds([hubId]);
              else {
                mainCanvas.setFocus(null);
                canvasSelCtrl.current?.clear(true);
              }
              setCanvasSelection({ kind: 'schedule', id });
            }}
            scheduleSession={schedView.scheduleSessionShown && (schedView.selectedSchedule || schedView.selectedHarness) ? { ...schedView.scheduleSessionShown, back: { label: schedView.selectedHarness?.name ?? schedView.selectedSchedule?.name ?? '', onBack: () => schedView.setScheduleSession(null) } } : null}
            scheduleFrom={view === 'schedules' && panelFrom ? { key: panelFrom, label: schedView.scheduleSessionShown?.session.title ?? schedView.selectedHarness?.name ?? schedView.selectedSchedule?.name ?? '' } : null}
            schedulePanel={
              schedView.selectedHarness ? (
                <HarnessSchedulePanel item={schedView.selectedHarness} now={now} sessionOf={(key) => homes.get(key) ?? allHomes.get(key) ?? null} onShowSession={showSessionFromPanel} onOpen={() => schedView.openHarness(schedView.selectedHarness!)} />
              ) : (
                renderSchedulePanel(schedView.selectedSchedule)
              )
            }
          />
        )}
      </div>
      <StatusBar
        usage={board?.usage ?? []}
        loading={loading}
        now={now}
        onRefresh={() => void refreshUsage()}
        onUsage={(account) => setUsageOf({ account: account ?? null })}
        onSignIn={startSignIn}
        training={board?.training}
        load={board?.load}
        machines={devices?.enabled ? devices.devices : undefined}
        onStopTraining={turnOffTraining}
        resets={board?.resets}
        onUseReset={resetLimits}
        onOpenUrl={(url) => openUrl(url).catch((e: unknown) => setToast(String(e)))}
        onReorder={(accounts) =>
          orderAccounts(accounts).catch((e: unknown) => {
            setToast(String(e));
            throw e;
          })
        }
        toast={<Toasts state={toasts} onUnarchive={(u) => setArchived(u.keys, false, u.title)} />}
        notices={
          <>
            {board?.meeting && <MeetingOffered offer={board.meeting} look="line" />}
            <Notices
              notices={notices}
              now={now}
              onDismiss={(n) => setDismissed((d) => [...d, noticeId(n)])}
              onAction={(a) => ('opens' in a ? openSettings('file') : 'signsIn' in a ? startSignIn(a.signsIn) : tryAgain(a.reviews, { error: setToast, info: setToast, busy: track }))}
            />
          </>
        }
      />
      <MainDialogs
        board={board}
        deviceLanes={deviceLanes}
        devices={devices}
        current={current}
        projectNow={projectNow}
        now={now}
        chrome={chrome}
        boardEdits={boardEdits}
        schedView={schedView}
        settings={settings}
        setSettings={setSettings}
        openSettings={openSettings}
        closeSettings={closeSettings}
        editConfig={editConfig}
        previewLane={previewLane}
        renamed={renamed}
        mergingDialog={mergingDone.dialog}
        helpersDialog={askingHelpers.dialog}
        reveal={reveal}
        setToast={setToast}
      />
    </div>
  );
  const projectIcons = useMemo(() => projectIconMap(projects), [projects]);
  return (
    <ProjectShown.Provider value={current}>
      <ProjectIcons.Provider value={projectIcons}>{page}</ProjectIcons.Provider>
    </ProjectShown.Provider>
  );
}
