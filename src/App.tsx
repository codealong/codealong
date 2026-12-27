// The main window. One project at a time, picked in the switcher at top left. The sidebar picks the
// view (mainViews.ts); it collapses to a rail. Queue lists everything that waits on you
// (QueuePage.tsx); Sessions every session, pinned ones first in your order; PRs the project's pull
// requests; Todo work you mean to hand an agent, and the sessions on it; the Board view one of the
// project's boards (boards/model.ts) as Kanban (KanbanView.tsx) or as Canvas (CanvasView.tsx).
// The box in the middle of the title bar opens the quick panel, the way into finding and starting
// anything; ⌘F finds in the whole window, as a browser's find does (ui/WindowFind.tsx), and ⌥⌘F
// filters the view's list (ui/ListBar.tsx).
// Keyboard map: the design system's Surfaces page.

import { useCallback, useEffect, useMemo, useRef, useState, type CSSProperties, type Dispatch, type SetStateAction } from 'react';
import { showContextMenu } from './contextMenu';
import type { BoardRow, Filter } from './lanes';
import { openUrl, orderAccounts, setPinned, setPinnedPrs, setPinnedWorktrees, showQuick, windowLabel, type Reveal } from './api';
import * as menus from './menus';
import { prRefOf } from './prLinks';
import { seenAhead } from './ahead';
import { usePins } from './pins';
import { statusSection, useTodoStore, type TodoItem } from './todos';
import type { ScheduleItem, Session } from './types';
import { useKeptSessions } from './kept';
import { shortOf, type DeviceFilter } from './devices';
import { leaveBotPage } from './botDialog';
import { NEW_PROJECT } from './ui/SettingsDialog';
import { useMergeDone } from './ui/MergeDone';
import { useBusyNotice } from './ui/useServerWait';
import { focusAtEnd } from './ui/focusTrap';
import { useDoneHelpers } from './ui/DoneHelpers';
import { Button, cx } from './ui/primitives';
import { ProjectTeam, TeamPage, type TeamAsk } from './ui/ProjectTeam';
import { useTeammateReveal } from './useTeammates';
import { withTeammates } from './teammates';
import { ProjectSwitcher } from './ui/ProjectSwitcher';
import { usePrLinks } from './ui/PrLink';
import type { PrRowItem } from './ui/PrsView';
import { Resizer } from './ui/Resizer';
import { headItem, type SessionItem } from './ui/SessionsView';
import { placeBy, type RepoName } from './groups';
import { useGroupPrefs } from './groupPrefs';
import { useBotOrder } from './bots';
import { FilterChips } from './ui/ListBar';
import { HarnessSchedulePanel, SchedulePanel, UnreadSchedulePanel } from './ui/SchedulePanel';
import type { PlaceActs } from './ui/PanelSession';
import { useBoardAsks } from './boards/useBoardAsks';
import { useBoardEdits } from './boards/useBoardEdits';
import { useDashboardsView, withDashboards } from './dashboards/useDashboardsView';
import { useBoards } from './boards/useBoards';
import { ThemeSwitch } from './ui/ThemeSwitch';
import { MachinesShown } from './ui/MachineChip';
import { StatusBar } from './ui/StatusBar';
import { Notices } from './ui/Notices';
import { noticeId } from './notices';
import { analyticsTitle, Sidebar } from './ui/Sidebar';
import { useNow } from './ui/useNow';
import { errorText, WindowReport } from './report';
import { useBoardHistory } from './useBoardHistory';
import { asQueued } from './queue';
import { SESSION_READS, shownSession as queueShown, useWaitingQueue } from './useWaitingQueue';
import { useViewQueues } from './useViewQueues';
import { useWaitingBoard } from './useWaitingBoard';
import { useBoard } from './useBoard';
import { useDevices, useObserve, useLinkedSessions } from './useDevices';
import { useTextSearch } from './useTextSearch';
import { useLatest } from './latest';
import { useMainKeys } from './mainKeys';
import { HISTORY_KEY, keptSelection, useKeepSelection, useMainPrefs, WINDOW_PROJECT } from './mainPrefs';
import type { MovingSession } from './mainCan';
import { panelKindOf, panelMaxed, shownSessionOf, useSelectedRow } from './mainSelection';
import { viewGroupActs, type GroupsHas } from './mainGroups';
import { AGES, saidView, type View } from './mainViews';
import { useListFind } from './useListFind';
import { useListPicks } from './useListPicks';
import type { SelectHow } from './picks';
import { useNewSession } from './useNewSession';
import { usePrMenus } from './usePrMenus';
import { useRevealAsks } from './useRevealAsks';
import { useRevealFind } from './useRevealFind';
import { useSavedViews } from './useSavedViews';
import { useSchedulesView } from './useSchedulesView';
import { runNoticeAction, useShownNotices } from './useShownNotices';
import { useShownTerminal } from './useShownTerminal';
import { useTodoView } from './useTodoView';
import { MainBar } from './ui/MainBar';
import { MainBoardList } from './ui/MainBoardList';
import { DashboardsHost } from './ui/dashboards/DashboardsHost';
import { QueuePage } from './ui/QueuePage';
import { BotPageHost, MainDialogs } from './ui/MainDialogs';
import { canvasBatchKeys, canvasPanelKind, MainPanel, type Drill } from './ui/MainPanel';
import { showPrTab } from './ui/PrInspector';
import { Toasts, useToasts } from './ui/Toasts';
import { NewSessionPanel } from './ui/NewSession';
import { MeetingOffered } from './ui/Meeting';
import { currentProject, projectsOf, type Facets } from './boardLists';
import { columnShown, type KanbanColumn } from './boardKanban';
import { neededArchivedKeysOf, panelArchivedTargets, useArchivedSessions } from './useArchivedSessions';
import type { SelectionBatch } from './canvas/selection';
import { useBoardLists } from './useBoardLists';
import { activeSessionRows, groupOfRow, sectionOfRow, useSectionFolds } from './sectionFolds';
import { keysIn } from './platform';
import { domIdOf, useMainReveal } from './useMainReveal';
import { useMainActions, useMainBasicActions } from './useMainActions';
import { useMainCanvas } from './useMainCanvas';
import { useMainSidebar } from './useMainSidebar';
import { useSideBots } from './useSideBots';
import { useMainWindowChrome, useNewWindowMenu } from './useMainWindowChrome';

const NO_PICKS: readonly string[] = [];

type Row = BoardRow | PrRowItem | TodoItem;
/** No rows, as one list, so what's keyed on the rows shown doesn't see a new one on every render. */
const NO_ROWS: Row[] = [];

/** A dragged panel width for the grid's style; left out, the panel takes its default from the CSS. */
const widthVar = (width: number | null) => (width == null ? undefined : `${width}px`);

export function App() {
  // The board, with changes you made that the engine hasn't shown yet on top (useBoard.ts).
  const { engine: engineBoard, board: localBoard, ahead, loadError, loading } = useBoard();
  // Your other devices (useDevices.ts): their worktrees join this device's in every view, with
  // your changes to their sessions too, and the sidebar's Devices narrow the views to one of them.
  const devices = useDevices();
  const [deviceFilter, setDeviceFilter] = useState<DeviceFilter>([]);
  const { board, deviceLanes } = useLinkedSessions(localBoard, devices, ahead);
  useObserve(engineBoard, devices);
  const prefs = useMainPrefs(board ? (board.experimental ?? {}) : null, (picked) => currentProject(picked, projectsOf(board?.projects ?? [], deviceLanes), loading));
  const { view, views, setView, age, lastLayout, canvasMode, setCanvasMode, boardsOn } = prefs;

  const [bayFilter, setBayFilter] = useState<readonly Filter[]>([]);
  // Sidebar facets (`boardLists.ts` `facetsIn`): agents/labels in Sessions, repos/labels/authors in PRs,
  // and shared `facets.labels` across Todo, Kanban and Canvas (picking a label in one narrows the others).
  const [facets, setFacets] = useState<Facets>({});
  /** Nothing in the sidebar hides anything: for showing a row wherever it is. */
  const clearFilters = useCallback(() => {
    setBayFilter([]);
    setFacets({});
  }, []);
  const [query, setQuery] = useState('');
  const [selectedKey, setSelectedKey] = useState(() => keptSelection(view));
  // The row gone on to (or followed across a bot session takeover), whose box takes the cursor.
  const [boxFocus, setBoxFocus] = useState<string | null>(null);
  // A click on a row's PR chip or worktree heading drills the right panel into it while keeping
  // the row selected; clicking that row again clears the drill.
  const [drill, setDrill] = useState<Drill | null>(null);
  // The session shown in Sessions as you moved it (menus.ts `moving`) until its copy takes its place.
  const [moving, setMoving] = useState<MovingSession | null>(null);
  const [savedViews, keepSaved] = useSavedViews();
  const sectionFolds = useSectionFolds(!!query);
  const groupPrefs = useGroupPrefs(!!query);
  const botOrder = useBotOrder();
  const [showDonePrs, setShowDonePrs] = useState(false);
  // What went wrong with something you did here, what's under way, and the ways back (Toasts.tsx),
  // said in the usage bar.
  const toasts = useToasts();
  const { setToast, track, report, setTodoUndo } = toasts;
  // What isn't working in the background (useShownNotices.ts): the engine's and this window's own,
  // less the ones dismissed, which stay dismissed across launches while they still stand.
  const { notices, setDismissed } = useShownNotices(board);
  const boardRead = !!board && !board.loading;

  const chrome = useMainWindowChrome(board, toasts);
  const { settings, openSettings, usageOf, setUsageOf, setMeetingsOpen, previewFor, setPreviewFor, renaming, setRenaming, setSnoozing, setCleaning, setDeleting, openRepo, zoom, reload, theme, logoStatus, pickTheme, barPlace, pickBarPlace, startSignIn, turnOffTraining, resetLimits, letExpire, updateCommandLine, openWindow } = chrome;
  // Merge and done…'s dialog (ui/MergeDone.tsx), over whatever the window shows, so one GitHub
  // refused comes back in front of you.
  const mergingDone = useMergeDone(true);
  // Mark as done's question about helpers whose work isn't over (menus.ts `doneHelpers`).
  const askingHelpers = useDoneHelpers();
  const doneHelpers = board ? { lanes: [...board.lanes, ...deviceLanes], ask: askingHelpers.ask } : undefined;
  /** Marks sessions seen, shown at once; the engine turning it down puts them back and says why. */
  const markSeen = useCallback(
    (keys: string[]) => {
      seenAhead(keys).catch((e: unknown) => setToast(errorText(e)));
    },
    [setToast],
  );
  const now = useNow(15_000);
  // A server too busy to answer, once this window shows a board and so has no loading screen to
  // say it on (useServerWait.ts).
  useBusyNotice(boardRead, now);
  // The list's find (useListFind.ts, ui/ListBar.tsx): open from ⌥⌘F or / until the keyboard leaves
  // it, and shown as long as it has words. It's over the list, so a panel taking the whole window
  // (⇧⌘F, `maxed` below) gives the list its place back as it opens.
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

  // Pinned sessions head the Sessions view, and pinned worktrees and PRs are kept in your order
  // too. Groups have an order of their own (groupPrefs.ts), so a repo has no pin.
  const sessionPins = usePins(board?.pinned, setPinned, setToast);
  const lanePins = usePins(board?.pinnedWorktrees, setPinnedWorktrees, setToast);
  const prPins = usePins(board?.pinnedPrs, setPinnedPrs, setToast);
  // Each view's groups opened past their fold, until the window closes (groups.ts).
  const [openGroups, setOpenGroups] = useState<ReadonlySet<string>>(() => new Set());
  const [openPrGroups, setOpenPrGroups] = useState<ReadonlySet<string>>(() => new Set());
  const [openTodoGroups, setOpenTodoGroups] = useState<ReadonlySet<string>>(() => new Set());
  const [openScheduleGroups, setOpenScheduleGroups] = useState<ReadonlySet<string>>(() => new Set());

  // The age filter: worktrees and sessions active since the cutoff. Pinned worktrees always
  // show on the board and in the sidebar, and pinned sessions in Sessions.
  const ageMs = AGES.find((a) => a.id === age)?.ms ?? 0;
  const cutoff = ageMs > 0 ? now - ageMs : 0;
  const since = (AGES.find((a) => a.id === age)?.title ?? '').replace(/^Active /, '');

  // The Todo view: the project's todos as the engine has them, with this window's changes on top
  // until the engine's board shows them.
  const todoStore = useTodoStore(board, setToast);
  const [showDoneTodos, setShowDoneTodos] = useState(false);
  const [showArchivedTodos, setShowArchivedTodos] = useState(false);
  // The columns of a board's Kanban that start folded (Done) and that you opened, by board and
  // column: each is a rail until it's opened.
  const [openedColumns, setOpenedColumns] = useState<ReadonlySet<string>>(() => new Set());
  // The board the Board view shows, of the project's boards (boards/useBoards.ts), none while the
  // project has none. The project is worked out as the lists work it out, which need the board.
  const boardsProject = prefs.scope;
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

  // What was said in sessions, here and on your other devices, for the search to find them by.
  const textSearch = useTextSearch(query, { ready: !!board, devices: deviceLanes.length > 0 });
  const [canvasSelection, setCanvasSelection] = useState<SelectionBatch>(null);
  const [displayedPrKey, setDisplayedPrKey] = useState<string | null>(null);
  const neededArchived = useMemo(
    () => neededArchivedKeysOf(board, shownBoard, selectedKey, { drill, devices, deviceFilter, view, ...panelArchivedTargets(view, canvasSelection, displayedPrKey) }),
    [board, shownBoard, selectedKey, drill, devices, deviceFilter, view, canvasSelection, displayedPrKey],
  );
  const onArchivedError = useCallback((e: unknown) => setToast(errorText(e)), [setToast]);
  const archivedState = useArchivedSessions({
    board,
    devices,
    deviceFilter,
    project: boardsProject,
    open: !sectionFolds.isFolded('archived') || !!query,
    query,
    said: textSearch.said,
    facets,
    neededKeys: neededArchived.keys,
    neededOriginKeys: neededArchived.originKeys,
    onError: onArchivedError,
  });
  const [, selectedSessionKey] = selectedKey?.split('::') ?? [];
  // What each view lists, from the board, the filters and the search (boardLists.ts).
  const lists = useBoardLists({
    sessionsOpen: view === 'sessions' && !loading,
    board,
    ahead,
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
    heldSession: view === 'sessions' ? selectedSessionKey : null,
    lanePins,
    prPins,
    sessionSort: prefs.sessionSort,
    sessionStarted: prefs.sessionStarted,
    sessionGroup: prefs.sessionGroup,
    groupOrders: groupPrefs.orders,
    botListing: botOrder,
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
  // New session opens the quick panel (ui/Quick.tsx) at a worktree, maybe for a todo, in the
  // project this window shows. The panel tells this window how the start goes.
  const projectNow = useLatest(current);
  const newSession = useCallback(
    (at: { laneId: string | null; todo?: string | null; todos?: string[]; prompt?: string; project?: string }) => {
      // The quick panel starts sessions on this device; one on another device's worktree starts without one.
      const laneId = at.laneId && shortOf(at.laneId) ? null : at.laneId;
      void showQuick({ project: projectNow.current, ...at, laneId, opener: windowLabel() });
    },
    [projectNow],
  );

  const mainCanvas = useMainCanvas({ board, loading, now, prefs, lists, boards, todoStore, query, said: textSearch.said, bayFilter, since, facets, setToast, selection: canvasSelection, setSelection: setCanvasSelection });
  const { canvas, applyBoard, focusIds: focusCanvasIds, keys: canvasKeys, sel: canvasSel, selCtrl: canvasSelCtrl, setFit: setCanvasFit, lane: canvasLane, pick: canvasPick, barLayout: boardBarLayout, canvasFacetOptions } = mainCanvas;
  // Making and changing the boards (boards/useBoardEdits.ts): the board or the column its dialog
  // makes or changes, what its menus and the dialogs' Save do, and Add to board › in the other
  // menus (one thing's or several of a kind picked together).
  const boardEdits = useBoardEdits({ boards, applyBoard, boardsOn, view, setView, lastLayout, current, projects, pickProject, setSelectedKey, report, board, rawLanes: lists.rawLanes, projectLanes: lists.projectLanes, todoStore, member: lists.member, allSubjects: lists.allSubjects, now });
  // What's pinned to the desktop, so menus offer to take it off (desktop.rs).
  const onDesktop = menus.useDesktopPins();
  // The sessions kept in windows of their own, so a session's menu offers to pop it out or show
  // its window (kept.rs `pop_session`).
  const keptSessions = useKeptSessions();

  // Nothing is listed until the board is read, so nothing can be selected: not the other devices'
  // rows that come first.
  const visible = loading ? NO_ROWS : view === 'sessions' ? lists.sessionRows : view === 'prs' ? lists.prVisible : view === 'todo' ? lists.todoVisible : view === 'kanban' ? lists.kanbanVisible : NO_ROWS;
  // The PRs view with none of its PRs yet, while GitHub's are on their way: it says it's reading
  // them, as the board does before its first read, rather than that there are none.
  const prsComing = boardRead && view === 'prs' && lists.prRows.length === 0 && lists.githubPrs === 'coming';
  const reading = loading || prsComing;
  // A session listed under another worktree now (its commands moved there) stays selected. When
  // the selected agent's line goes (you marked it seen, it stopped), the selection stays
  // on its worktree rather than jumping to the top. A todo that leaves the list (marked done
  // while Done is folded, or no longer matching the search or a filter) stays in the panel: the
  // next key you press is still about the todo you see, and an edit in progress isn't cut off. A
  // PR that leaves it stays the same way: one you merge moves under Merged & closed, folded,
  // as you confirm it (ahead.ts `mergeAhead`), and its panel says how the merge went. A session
  // you're moving stays in Sessions' panel as it was until its copy takes its place (`moving`).
  const held = view === 'sessions' && moving && moving.from.session.key === selectedSessionKey ? moving.from : undefined;
  // In Sessions, a worktree selected by its id is selected whether the list has its heading or not
  // (one shown from elsewhere, `focusLane`, in a list not grouped by worktree or with no session of
  // it): its panel shows, and ⌘N, ⌃`, Enter and its chords act on it.
  const chosenLane = useMemo(() => {
    const lane = view === 'sessions' && selectedKey && !selectedKey.includes('::') ? laneById.get(selectedKey) : undefined;
    return lane ? headItem(lane) : undefined;
  }, [view, selectedKey, laneById]);
  const [pendingKanbanNonAgent, setPendingKanbanNonAgent] = useState<string | null>(null);
  const activeSessions = useMemo(() => activeSessionRows(lists.sessionParts), [lists.sessionParts]);
  const archivedSelected = view === 'sessions' && selectedSessionKey ? archivedState.byKey.get(selectedSessionKey) : undefined;
  const followNew = useRef<(from: string, to: string | null) => void>(() => {});
  const { selected, botFollowed, shownDrill, showNamedPr } = useSelectedRow({
    view, loading, selectedKey, setSelectedKey, visible, drill, setDrill, setBoxFocus, onFollowKey: followNew,
    showArchived: sectionFolds.showArchived,
    has: { todoItems: lists.todoItems, prRows: lists.prRows, held, activeSessions, archivedSelected, chosenLane, preferNonAgent: view === 'kanban' && !!shownBoard && pendingKanbanNonAgent === shownBoard.id },
  });
  useKeepSelection(view, selected?.key);
  const activePrKey = view === 'prs' && selected?.kind === 'pr' ? selected.pr.key : null;
  useEffect(() => setDisplayedPrKey(activePrKey), [activePrKey]);
  const selectedLane = selected?.lane ?? null;
  // What the find bar in a session's panel opens on, wherever the panel shows it (useRevealFind.ts):
  // for a session this window's search found by what was said in it, the words it found there; else
  // the words the quick panel found it by (`Reveal.find`), until another session is selected or a
  // search is typed here.
  const { findIn, setRevealFind } = useRevealFind({ selectedSessionKey, query, saidOf: lists.saidOf });
  // The runs of todos listed in your order, which ⌃⌘↑ ⌃⌘↓ move one within: the Todo view's open
  // sections while it's sorted by status. The Kanban view moves a card in its column itself
  // (`kanbanKeys`).
  const todoRuns = useMemo(
    () => (view === 'kanban' || prefs.todoGroup !== 'none' || prefs.todoSort !== 'status' ? [] : lists.todoSecs.filter((s) => s.id !== 'done' && s.id !== 'archived' && statusSection(s.id)).map((s) => s.rows)),
    [view, lists.todoSecs, prefs.todoGroup, prefs.todoSort],
  );

  // Shared ref synced to `useMainReveal`'s latest handler once `focusLane` and `takeLink` exist.
  const reveal = useRef<(r: Reveal) => void>(() => {});
  // A terminal of Codealong's the server asked to show (useShownTerminal.ts): its session's panel,
  // or a window of its own for one that's no session's, once the board says whose it is.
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
  // The Dashboards view, and its dashboards in the sidebar (useDashboardsView.ts).
  const dashView = useDashboardsView({ on: !!board?.experimental?.dashboards, view, setView, current, projects, board: localBoard, boards: boards.all, subjects: lists.allSubjects, homes: allHomes, reveal, pickProject, open, report, now });

  // The Todo view's picks and its box, and what's done to todos from here (useTodoView.ts).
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
    onTodo: view === 'todo',
    clearFilters,
    setQuery,
    onDesktop,
    boardItems: boardEdits.boardItems,
  });

  // A PR in a session's, worktree's or todo's panel, from its chip (`showPrOf`), or a worktree in
  // any panel, from its chip or a link (`focusLane`), until you go back or press its row again
  // (`pressRow`). It's tied to the panel it came from: selecting another row leaves it. Rows
  // picked together show their own panel over it (MainPanel.tsx). A session a PR's or todo's panel
  // lists shows in the peek instead (MainPanel.tsx `peekFromPanel`), and the canvas shows each
  // thing on its own card, so nothing there shows in another's place.
  /** A press on a list's row, before it selects the row. On the row whose panel shows a PR or
   *  worktree in its place, it brings the row's own panel back, which selecting a row that's
   *  selected already wouldn't. */
  const pressRow = (key: string, how: SelectHow) => {
    if (how === 'one' && drill?.from === key) setDrill(null);
  };
  // The Schedules view (useSchedulesView.ts): the schedule selected and a session selected under
  // it, whose panel shows meanwhile; the project's schedules as the find narrows them and as the
  // view lists them, and the ones the harnesses keep themselves; and what's done to them from its
  // rows, panel and menus. In the Schedules view, that session is what the window's keys act on
  // (`scheduleRow`), as a row selected in a list is elsewhere (mainKeys.ts).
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
    groupOrder: ((by) => (by ? groupPrefs.orders[by] : undefined))(placeBy(prefs.scheduleGroup)),
    openScheduleGroups,
    report,
    setToast,
    open,
  });
  // What the panel beside the list shows, which what a chip or a group's heading shows in its
  // place (`drill`) belongs to: the row selected, and in Schedules the schedule selected or the
  // session shown under it.
  const panelFrom =
    view === 'schedules'
      ? schedView.selectedKey
        ? `schedule:${schedView.selectedKey}${schedView.scheduleSessionShown ? `/${schedView.scheduleSessionShown.session.key}` : ''}`
        : null
      : view !== 'canvas' && todoView.pickedRows.length === 0
        ? (selected?.key ?? null)
        : null;
  useEffect(() => {
    if (drill && drill.from !== panelFrom && !(botFollowed && drill.from === selectedKey)) setDrill(null);
  }, [drill, panelFrom, botFollowed, selectedKey]);

  // Where a new session starts: the selected worktree, session or PR's worktree; for a PR with
  // no worktree on this Mac, its repo's main checkout.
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

  // Keyed on the row's key, which is all its id is made of: the row itself is a new object on
  // every push, and scrolling then would pull the list back from where you'd scrolled it.
  useEffect(() => {
    const key = selected?.key;
    if (key !== undefined) document.getElementById(domIdOf(key))?.scrollIntoView({ block: 'nearest' });
  }, [selected?.key]);

  // Working through what waits on you from a session's panel in Sessions (useWaitingQueue.ts,
  // which the notch and the quick panel go by too): ⌘⏎ in its box sends (or allows the call it
  // waits on) and goes on to the next listed that waits on you, ⌘E marks a finished turn seen and
  // goes on, and ⌘] (or ⌥⇧↓) skips to it, ⌘[ (or ⌥⇧↑) back; a skipped one comes round again after the
  // rest. The ones dealt with stay out until they wait on you anew, since an allowed call isn't
  // shown ahead of the board.
  // What differs here: ⌘E is this window's to run (it marks seen in every view), a session that
  // leaves what waits on you without having waited stays selected (archiving down a list of old
  // sessions doesn't jump to one that needs you), and ⌥↑ ⌥↓ and ⌃- ⌃⇧- are the window's own,
  // which work in every view (`move`, `travel`). The one gone on to takes the cursor in its box
  // unless the caller says the keyboard stays where it is.
  const queue = useWaitingQueue<SessionItem, boolean>({
    waiting: lists.waitingRows,
    // In the order `[queue]` puts what waits on you in: of the sessions', needs you and Your turn.
    reads: asQueued(SESSION_READS, board?.queue),
    shown: view === 'sessions' && selected?.kind === 'agent' ? queueShown(selected.session) : null,
    show: (row, box = true) => {
      unfoldSessionRow(row.key);
      if (box) setBoxFocus(row.key);
      setSelectedKey(row.key);
    },
    markSeen: (key) => markSeen([key]),
    leftStays: true,
  });
  // Next in PRs, Todo and Kanban, and on from each view to the next where its own run out
  // (useViewQueues.ts), the strip over every panel going by it.
  const viewQueues = useViewQueues<SessionItem>({
    view: saidView(view, canvasMode),
    selected,
    board,
    project: current,
    now,
    prListed: lists.prVisible,
    todoListed: lists.todoVisible,
    kanbanListed: lists.kanbanVisible,
    sessions: {
      waiting: lists.waitingRows,
      reads: asQueued(SESSION_READS, board?.queue),
      queue,
      show: (row) => {
        unpick.current();
        unfoldSessionRow(row.key);
        setBoxFocus(row.key);
        setSelectedKey(row.key);
      },
    },
    setView,
    // One row, as a click selects it: what was picked together isn't picked again as it comes back.
    select: (key) => {
      unpick.current();
      setSelectedKey(key);
    },
  });
  const stepView = useLatest(viewQueues.step);
  /** A session's menu, its chords or the strip's buttons took it off what waits on you (snoozed,
   *  closed, archived, marked seen): from the one shown in Sessions, on to the next that waits, as
   *  ⌘E goes, the keyboard staying where it was. */
  const leftAndOn = (s: Session, done: menus.Left) => void queue.left(s.key, done, !!document.activeElement?.closest('.ca-sessinsp .ca-composer'));
  // Only when the selection moves: the row gone on to keeps its claim on the cursor until then.
  useEffect(() => {
    const key = selected?.key;
    setBoxFocus((box) => (box && key !== box ? null : box));
  }, [selected?.key]);

  // A start the quick panel left for its first prompt (useNewSession.ts, newSession.ts): Sessions'
  // panel shows it in place of the selected row's until another row is picked, and once sent, until
  // the board lists the session it started, which then takes its place with the cursor in its box.
  const { newShown, setNewShown, sendNew, placeNew, openNew } = useNewSession({ selectedKey, board, deviceLanes, reveal, setBoxFocus, report });
  followNew.current = (from, to) => setNewShown((n) => (n && n.over === from ? { ...n, over: to } : n));
  // A session you click in Sessions is one you mean to answer: the cursor goes to its panel's box,
  // once the click has given the list the keyboard, as a press does. The list's chords work from
  // the box too (`listChord`), and Escape in the box gives the list the keyboard back.
  const listRef = useRef<HTMLDivElement>(null);
  const focusBox = () => window.setTimeout(() => focusAtEnd('.ca-sessinsp .ca-composer textarea'));

  // Back and forward through the sessions you looked at (history.ts): the one whose conversation
  // the panel shows, in Sessions, from a schedule's, or as the canvas's selected card. One a PR's or
  // todo's panel shows in the peek isn't among them: the panel stays on the PR or todo.
  const shownSession = shownSessionOf(view, { scheduleSession: schedView.scheduleSessionShown?.session.key ?? null, drilled: !!drill, selected, canvasSel });
  // Where ⌃` opens a terminal (mainKeys.ts): in the folder of that session, or of the session whose
  // line is selected on the board, else of the worktree a new session would start in.
  const terminalAt = useMemo(() => {
    const home = shownSession ? (homes.get(shownSession) ?? allHomes.get(shownSession)) : selected?.kind === 'agent' ? selected : undefined;
    if (home) return { lane: home.lane, session: home.session };
    const lane = startLaneId ? laneById.get(startLaneId) : undefined;
    return lane ? { lane, session: null } : null;
  }, [shownSession, homes, allHomes, selected, startLaneId, laneById]);
  // Back/forward history across sessions and Boards (useBoardHistory.ts, boardHistory.ts, history.ts).
  const { history: sessionHistory, travel, historyTitle } = useBoardHistory({
    storageKey: HISTORY_KEY, view, shownBoard, boardBarLayout, shownSession, selected, selectedKey,
    pendingKanbanNonAgent, setPendingKanbanNonAgent, kanbanVisible: lists.kanbanVisible, boardsOn, allBoards: boards.all,
    current, cutoff, pinnedKeys: sessionPins.set, activeSessions, archivedListed: lists.sessionParts.archived,
    homeOf: (key) => homes.get(key) ?? allHomes.get(key), pickProject, pickBoard: boards.pick, setView, setCanvasMode, setSelectedKey,
    clearDrill: () => setDrill(null), setCanvasSelection, focusCanvas: (id) => focusCanvasIds([id]),
    clearCanvasSelection: () => { mainCanvas.setFocus(null); canvasSelCtrl.current?.clear(); },
    unfoldSessionRow, revealSession: (laneId, key) => reveal.current({ kind: 'session', laneId, key }), sayQueue: queue.say, setBoxFocus,
  });

  // Rows picked together in Sessions (including worktree headings when grouped by worktree),
  // standalone session cards on Kanban, and PRs, and what's done to all of them (useListPicks.ts);
  // Todo and Kanban todo cards use useTodoView's own picks.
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
  // What Next takes the window to is one row (useViewQueues.ts): nothing stays picked in any list.
  const unpick = useLatest(() => {
    picks.sessions.clear();
    picks.worktrees.clear();
    picks.prs.clear();
    todoView.clearPick();
  });

  const clearForReveal = () => { clearFilters(); lists.teammates.revealMine(); };
  const mainActs = useMainActions({
    board, devices, prefs, lists, boards, toasts, todoStore, todoView, groupPrefs, botOrder, mainCanvas, columnOpen,
    selected, setSelectedKey, panelFrom, drill, setDrill, moving, setMoving, setBoxFocus, activeSessions,
    unfoldSessionRow, clearFilters: clearForReveal, setQuery, open, openRow, setArchived, newSession, reveal, queue, leftAndOn,
    picks, sessionPins, lanePins, onDesktop, keptSessions, mergingDone, doneHelpers, boardItems: boardEdits.boardItems,
    facets, setFacets, focusBox, setRenaming, setPreviewFor, openSettings, setCleaning, setDeleting,
  });

  // A PR's menus (usePrMenus.ts): its right-click menu with this window's own, the same menu
  // where a worktree or a session shows the PR on a chip, and Review with… dropped from a button.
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

  // What `codealong board …` asks of the main window: a board's Kanban and canvas, moving a card,
  // arranging its canvas (boards/useBoardAsks.ts).
  useBoardAsks({ deviceLanes, deviceFilter, shown: shownBoard, canvas, apply: boards.apply });

  // What's asked of this window from outside it (useRevealAsks.ts): what the bar, the quick panel
  // or a card on the desktop asks it to show, and a link to a session or a todo clicked in another
  // app, which macOS opens with Codealong: taken once this window hears what it's told to show,
  // and whenever the app says there's one (`takeLink`).
  const takeLink = useRevealAsks({ board, devices, deviceLanes, reveal, setToast, todoStore });
  const { reveal: mainReveal, setScrollTo } = useMainReveal({
    board,
    devices,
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
    unpick: () => unpick.current(),
    visible,
    setDeviceFilter,
    setQuery,
    clearFilters: clearForReveal,
    setDrill,
    setSnoozing,
    setRevealFind,
    setShowArchived: sectionFolds.setShowArchived,
    setShowArchivedBots: botOrder.setShowArchivedBots,
    unfoldSection: sectionFolds.unfold,
    setShowDonePrs,
    setOpenGroups,
    setOpenPrGroups,
    setOpenTodoGroups,
    pickProject,
    focusCanvasIds,
    unfoldSessionRow,
    openNew, setBoxFocus,
    showTerminal, openSettings,
    focusLane: mainActs.focusLane,
    setToast,
    takeLink,
  });
  // A teammate's session that Team shows: in Sessions, picked once it's read (useTeammates.ts).
  const showShared = (key: string) => {
    prefs.setView('sessions');
    clearFilters();
    setDeviceFilter([]);
    setQuery('');
    setDrill(null);
    lists.teammates.reveal(key);
  };
  const [teamAsk, setTeamAsk] = useState<TeamAsk | null>(null);
  const teamAsked = useCallback(() => setTeamAsk(null), []);
  const revealed = withTeammates(withDashboards((r) => mainReveal.current(r), dashView.show), { project: current, projects: projects.map((p) => p.name), pickProject, show: showShared, write: (ask) => { prefs.setView('team'); setTeamAsk(ask); } });
  // Shown in place of a bot's settings, which hold it off while they ask about what you changed.
  reveal.current = (r) => {
    leaveBotPage();
    revealed(r);
  };
  // Selected among every row Sessions has, folded ones too: its section or group opens for it.
  const selectRevealed = useCallback((key: string) => {
    setSelectedKey(key);
    unfoldSessionRow(key);
    setScrollTo(key);
  }, [setScrollTo, unfoldSessionRow]);
  useTeammateReveal(lists.teammates, { age: prefs.age, setAge: prefs.setAge, setHelpersShownList: prefs.setHelpersShownList, listed: activeSessions, select: selectRevealed, report: setToast });

  // The Board view with no board to show: nothing can be selected, so it has no panel.
  const boardless = ((view === 'kanban' || view === 'canvas') && !shownBoard) || view === 'dashboards' || view === 'team';
  const boardHidden = (view === 'kanban' || view === 'canvas') && prefs.boardPanelHidden;
  // Which panel is on the right, for its width: the view's own, or on the canvas the selected card's.
  const panelKind = panelKindOf(view, { boardless, boardPanelHidden: prefs.boardPanelHidden, scheduleSession: !!schedView.scheduleSessionShown, canvasKind: canvasPanelKind(canvasPick), selectedKind: picks.sessions.rows.length > 0 ? 'agent' : selected?.kind });
  const panelWidth = { pr: prefs.prPanelWidth, todo: prefs.todoPanelWidth, session: prefs.sessionPanelWidth, schedule: prefs.schedulePanelWidth, lane: prefs.inspectorWidth };
  const setPanelWidth = { pr: prefs.setPrPanelWidth, todo: prefs.setTodoPanelWidth, session: prefs.setSessionPanelWidth, schedule: prefs.setSchedulePanelWidth, lane: prefs.setInspectorWidth };
  // The panel takes the whole window: one session's in Sessions, one PR's in PRs (⇧⌘F).
  const maxed = panelMaxed(view, panelKind, { panelMax: prefs.panelMax, prPanelMax: prefs.prPanelMax, pickedSessions: picks.sessions.rows.length, pickedPrs: picks.prs.rows.length, selectedKind: selected?.kind });

  useMainKeys({
    view,
    views,
    settings: settings ?? usageOf,
    previewFor,
    renaming,
    panelMax: prefs.panelMax,
    // Under a schedule, the session selected there (`scheduleRow`): Return opens it, and its menu's
    // and its worktree's keys act on it.
    selected: view === 'schedules' ? schedView.scheduleRow : selected,
    visible,
    pickedRows: todoView.pickedRows,
    // The Todo view's keys act on its picks themselves (useTodoView.ts): ⌘A and Esc are the lists' own.
    listPicks: picks.keys ?? (view === 'canvas' ? canvasBatchKeys(canvasPick, picks.batch, canvasSelCtrl) : view === 'todo' || view === 'kanban' ? { count: todoView.pickedRows.length, step: () => {}, all: todoView.pickAll, clear: todoView.clearPick, actions: () => null } : null),
    selectedLane: view === 'schedules' ? (schedView.scheduleRow?.lane ?? null) : selectedLane,
    startLaneId,
    terminalAt,
    shownSession,
    projects,
    pinnedRows: lists.pinnedRows,
    botsListed: lists.botsListed,
    orderedLanes: mainActs.orderedLanes,
    pinnedPrRows: lists.pinnedPrRows,
    sessionPins,
    prPins,
    searchRef,
    listRef,
    canvasKeys,
    kanbanKeys: mainActs.kanbanKeys,
    gPending,
    todoKeys: todoView.todoKeys,
    travel,
    actionsRef: mainActs.actionsRef,
    openSettings,
    runQueue: queue.run,
    stepView,
    toggleSidebar: prefs.sidebarToggle(maxed),
    pickProject,
    startForTodos: todoView.startForTodos,
    startForTodo: todoView.startForTodo,
    newSession,
    openFind: view === 'team' ? () => document.querySelector<HTMLButtonElement>('.ca-team-search')?.click() : openFind,
    setQuery,
    setCanvasFit,
    openRow,
    setView,
    togglePanelMax: prefs.togglePanelMax,
    togglePrPanelMax: prefs.togglePrPanelMax,
    movePinnedSession: mainActs.movePinnedSession,
    moveBot: mainActs.moveBot,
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

  useNewWindowMenu(current, openWindow);
  // In the switcher, the button on the project you're looking at does the same (its tooltip
  // says ⌘⇧N); on another project it brings that project's window forward if it has one.
  const switcherWindow = (name: string) => openWindow(name, name === current);

  /** Opens a folded group, or folds it again. */
  const toggleIn = (set: Dispatch<SetStateAction<ReadonlySet<string>>>) => (key: string) =>
    set((o) => {
      const next = new Set(o);
      if (!next.delete(key)) next.add(key);
      return next;
    });
  /** A repo's menu, on its heading: its page on GitHub, its name. */
  const repoMenu = (_key: string, repo: RepoName) => void showContextMenu(menus.repoMenu(repo, { report })).catch((e: unknown) => setToast(String(e)));
  /** What a group's heading does (Groups.tsx, mainGroups.ts). */
  const groupsHas: GroupsHas = { focusLane: mainActs.focusLane, picks, pressRow, setSelectedKey, open, repoMenu, laneMenu: mainActs.laneMenu, lanePrMenu: prMenus.lanePrMenu, showPrOf: mainActs.showPrOf, openLanePr: mainActs.openLanePr };
  const groupActs = viewGroupActs(groupsHas, 'sessions', true, prefs.sessionGroup, lists.groupedSecs, groupPrefs, toggleIn(setOpenGroups));
  const prGroupActs = viewGroupActs(groupsHas, 'prs', false, prefs.prGroup, lists.groupedPrs, groupPrefs, toggleIn(setOpenPrGroups));
  const todoGroupActs = viewGroupActs(groupsHas, 'todo', false, prefs.todoGroup, lists.groupedTodos, groupPrefs, toggleIn(setOpenTodoGroups));
  const scheduleGroupActs = viewGroupActs(groupsHas, 'schedules', false, prefs.scheduleGroup, schedView.scheduleListed.grouped, groupPrefs, toggleIn(setOpenScheduleGroups));

  const sidebar = useMainSidebar({
    prefs,
    lists,
    boards,
    canvas,
    schedView,
    waitingBoard: useWaitingBoard(engineBoard, localBoard, devices, deviceLanes).everywhere,
    todoStore,
    canvasFacetOptions,
    setCanvasFit,
    facets,
    setFacets,
    devices,
    deviceFilter,
    setDeviceFilter,
    bayFilter,
    setBayFilter,
    pickProject,
    savedViews,
    keepSaved,
    setToast,
    now,
    loading,
  });
  const sideBots = useSideBots({ view, selectedKey: selected?.key, now, board, project: current, lists, botOrder, picks, reveal, pressRow, unfoldSection, focusBox, onMenu: (r) => mainActs.sessionMenu(r.lane, r.session, 'session') });
  const filterChips = <FilterChips filters={sidebar.listFilters} onClearAll={sidebar.clearListFilters} />;

  // PR links in conversations and descriptions (PrLink.tsx): a click shows the PR as its chip
  // does, and their cards show the PR and its sessions here. A link to a session or a todo
  // (SessionLink.tsx) shows it here the same way.
  // Live worktrees (plus any archived sessions still carried on a lane, e.g. older remote replicas).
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
      showSchedule: (schedule) => reveal.current({ kind: 'schedule', id: schedule.id }),
      showBot: (bot) => reveal.current({ kind: 'bot', id: bot.id }),
      openSession: (lane, session) => open(lane, session.openTarget),
      sessionMenu: (lane, s) => mainActs.sessionMenu(lane, s, 'worktree'),
      prMenu: (url, pr) => {
        if (pr) prMenus.prMenu(lists.prRowOf(pr));
        else void showContextMenu(menus.prMenu({ url, number: prRefOf(url)?.number ?? 0 }, { report })).catch((e: unknown) => setToast(String(e)));
      },
    },
    board, deviceLanes, devices?.devices,
  );

  const renderSchedulePanel = (item: ScheduleItem | null, places: PlaceActs) => (
    <SchedulePanel
      item={item}
      now={now}
      homes={allHomes}
      places={places}
      onShowSession={mainActs.showSessionFromPanel}
      botOf={(id) => board?.bots?.find((b) => b.id === id)}
      {...schedView.panelActs(item)}
    />
  );

  // Everything in it says a worktree's or a PR's project where it isn't the one shown
  // (ProjectSaid.tsx): under All projects, everywhere.
  const page = (
    <div className="ca-win ca-win--app">
      <MainBar
        board={board}
        elsewhere={deviceLanes}
        now={now}
        sideCollapsed={prefs.sideCollapsed || maxed}
        onToggleSidebar={prefs.sidebarToggle(maxed)}
        history={sessionHistory}
        historyTitle={historyTitle}
        onTravel={(dir) => (leaveBotPage(), travel.current(dir, false))}
        switcher={<ProjectSwitcher logoStatus={logoStatus} projects={projects} current={current} total={lists.totalLanes} actions={lists.actions} onPick={(name) => (leaveBotPage(), pickProject(name))} onOpenWindow={switcherWindow} onAddProject={() => openSettings('projects', NEW_PROJECT)} onEditProjects={() => openSettings('projects')} />}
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
          now={now}
          views={sidebar.sideViews}
          view={view === 'kanban' || view === 'canvas' ? 'board' : view}
          onView={(id) => setView(id === 'board' ? lastLayout : (id as View))}
          boards={sidebar.sideBoards}
          board={shownBoard?.id ?? null}
          onBoard={(id) => (id ? boardEdits.showBoard(id) : setView(lastLayout))}
          onBoardMenu={(id) => boardEdits.boardMenu(id === null ? null : (boards.boards.find((b) => b.id === id) ?? null))}
          onNewBoard={() => boardEdits.setBoardEdit({ board: null })}
          dashboards={board?.experimental?.dashboards ? dashView.side : null}
          bots={sideBots}
          machines={{ devices, load: board?.load }}
          needs={sidebar.sideStatuses.find((x) => x.id === 'needs')?.count ?? 0}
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
        {view === 'team' ? <TeamPage /> : view === 'dashboards' ? <DashboardsHost v={dashView} /> : view === 'queue' ? <QueuePage engineBoard={engineBoard} board={localBoard} devices={devices} deviceLanes={deviceLanes} project={current} loading={loading} reveal={(r) => reveal.current(r)} setView={setView} onResize={setPanelWidth.session} /> : <MainBoardList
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
          deviceFilter={deviceFilter}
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
          viewFilters={sidebar.viewFilters}
          selected={selected}
          setSelectedKey={setSelectedKey}
          pressRow={pressRow}
          open={open}
          openRow={openRow}
          setToast={setToast}
          setTodoUndo={setTodoUndo}
          reveal={reveal}
          columnOpen={columnOpen}
          toggleColumn={toggleColumn}
          groupActs={groupActs}
          prGroupActs={prGroupActs}
          todoGroupActs={todoGroupActs}
          scheduleGroupActs={scheduleGroupActs}
          focusBox={focusBox}
          drill={shownDrill}
          setDrill={setDrill}
          showDonePrs={showDonePrs}
          setShowDonePrs={setShowDonePrs}
          showDoneTodos={showDoneTodos}
          setShowDoneTodos={setShowDoneTodos}
          showArchivedTodos={showArchivedTodos}
          setShowArchivedTodos={setShowArchivedTodos}
        />}
        {/* Until the board is read, or the PRs view's PRs, the panel has nothing to show either: the board takes its room. */}
        {panelKind && !reading && view !== 'queue' && <Resizer panel="after" cssVar="--panel-w" onResize={setPanelWidth[panelKind]} />}
        {!reading && !boardless && !boardHidden && view !== 'queue' && (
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
            drill={shownDrill}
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
            showLaneFromPanel={mainActs.showLaneFromPanel}
            showSessionFromPanel={mainActs.showSessionFromPanel}
            showTodoFromPanel={mainActs.showTodoFromPanel}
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
            scheduleSession={schedView.scheduleSessionShown && (schedView.selectedSchedule || schedView.selectedHarness) ? { ...schedView.scheduleSessionShown, back: { label: schedView.selectedName, onBack: () => schedView.setScheduleSession(null) } } : null}
            scheduleFrom={view === 'schedules' && panelFrom ? { key: panelFrom, label: schedView.scheduleSessionShown?.session.title ?? schedView.selectedName } : null}
            schedulePanel={(places) =>
              schedView.selectedHarness ? (
                <HarnessSchedulePanel item={schedView.selectedHarness} now={now} sessionOf={(key) => homes.get(key) ?? allHomes.get(key) ?? null} onShowSession={(_lane, s) => schedView.showSessionHere(s.key)} onOpen={() => schedView.openHarness(schedView.selectedHarness!)} />
              ) : schedView.selectedUnread ? (
                <UnreadSchedulePanel item={schedView.selectedUnread} botName={(id) => board?.bots?.find((b) => b.id === id)?.name ?? null} onDeleted={report.info} />
              ) : (
                renderSchedulePanel(schedView.selectedSchedule, { ...places, onShowSession: (_lane, s) => schedView.showSessionHere(s.key) })
              )
            }
          />
        )}
        <BotPageHost board={localBoard} devices={devices} now={now} back={sidebar.viewLabel} report={report} onShowSchedule={(id) => reveal.current({ kind: 'schedule', id })} onShowBot={(id) => reveal.current({ kind: 'bot', id })} onShowSession={(laneId, key) => reveal.current({ kind: 'session', laneId, key })} />
      </div>
      {/* The window's status bar: what every account has left, what's under way
          and what isn't working, at its foot, out of the way of what you read and act on. */}
      <StatusBar
        usage={board?.usage ?? []}
        loading={loading}
        now={now}
        onUsage={(account) => setUsageOf({ account: account ?? null })}
        onSignIn={startSignIn}
        training={board?.training}
        load={board?.load}
        machines={devices?.enabled ? devices.devices : undefined}
        onStopTraining={turnOffTraining}
        resets={board?.resets} onUseReset={resetLimits} onLetExpire={letExpire}
        cliVersions={board?.cliVersions} onUpdateCli={updateCommandLine}
        onOpenUrl={(url) => openUrl(url).catch((e: unknown) => setToast(String(e)))}
        onReorder={(accounts) =>
          orderAccounts(accounts).catch((e: unknown) => {
            setToast(String(e));
            throw e;
          })
        }
        toast={<Toasts state={toasts} onUnarchive={(u) => setArchived(u.keys, false, u.title)} onOpenSession={(key) => { unpick.current(); reveal.current({ kind: 'session', laneId: '', key }); }} />}
        notices={
          <>
            {/* The meeting about to start (meetings.rs), to take its notes: where there's room for it
                whatever the window's width, beside what else the window has to say. */}
            {board?.meeting && <MeetingOffered offer={board.meeting} look="line" />}
            <Notices
              notices={notices}
              now={now}
              onDismiss={(n) => setDismissed((d) => [...d, noticeId(n)])}
              onAction={(a) =>
                'opens' in a ? openSettings('file') : 'signsIn' in a ? startSignIn(a.signsIn) : runNoticeAction(a, report)
              }
            />
          </>
        }
      />
      <MainDialogs
        board={localBoard}
        deviceLanes={deviceLanes}
        devices={devices}
        current={current}
        projectNow={projectNow}
        now={now}
        chrome={chrome}
        boardEdits={boardEdits}
        schedView={schedView}
        mergingDialog={mergingDone.dialog}
        helpersDialog={askingHelpers.dialog}
        reveal={reveal}
        report={report}
      />
    </div>
  );
  return (
    <ProjectTeam shown={view === 'team'} show={() => setView('team')} personal={() => setView('todo')} showPull={showNamedPr({ prs: board?.prs, prRowOf: lists.prRowOf, reveal: (r) => reveal.current(r), select: (key) => { prefs.setView('prs'); setDrill(null); setSelectedKey(key); } })} project={current} projects={projects} bots={board?.bots} homeOf={(key) => homes.get(key) ?? allHomes.get(key)}
      onShow={mainActs.showSessionFromPanel} onShowShared={showShared} ask={teamAsk} asked={teamAsked} onNew={(prompt, project) => newSession({ laneId: null, project, prompt })} report={setToast}>
      <WindowReport.Provider value={report}><MachinesShown devices={devices} usage={board?.usage}>{page}</MachinesShown></WindowReport.Provider>
    </ProjectTeam>
  );
}
