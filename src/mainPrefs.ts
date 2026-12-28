// Persisted view, selection, sort, group, age, density, and panel-width preferences for the main
// window (App.tsx). Each stored preference is validated through its codec so stale or unknown values
// fall back cleanly to defaults.

import { useCallback, useEffect, useMemo, useState } from 'react';
import type { ListGroupBy, ScheduleGroupBy } from './groups';
import { AGES, VIEWS, viewsFor, type Age, type View } from './mainViews';
import type { ScheduleSort } from './schedules';
import { asText, flag, oneOf, readStored, strings, textByName, useStored, writeStored } from './stored';
import type { TodoSort } from './todos';
import { toggleShown } from './boardLists';
import type { BoardLayout } from './ui/BoardBar';
import type { CanvasMode } from './ui/CanvasHost';
import type { RowLines } from './ui/ListBar';
import { PR_GROUPS, PR_SORTS, PR_TABS, type PrGroupBy, type PrSort, type PrTab } from './ui/PrsView';
import { usePanelWidth } from './ui/Resizer';
import { SCHEDULE_GROUPS, SCHEDULE_SORTS } from './ui/SchedulesView';
import { SESSION_GROUPS, SESSION_ROWS, SESSION_SORTS, STARTED_PLACES, type SessionSort, type StartedPlace } from './ui/SessionsView';
import { TODO_SORTS } from './ui/TodoView';

declare global {
  interface Window {
    /** Set on a project's own window before the page loads. */
    __CODEALONG_PROJECT__?: string;
  }
}

/** The project this window was opened for; null in the main window. */
export const WINDOW_PROJECT = typeof window !== 'undefined' ? (window.__CODEALONG_PROJECT__ ?? null) : null;
/** Each window keeps its own session navigation history. */
export const HISTORY_KEY = WINDOW_PROJECT ? `codealong.sessionHistory:${WINDOW_PROJECT}` : 'codealong.sessionHistory';
/** A key of this window's own: the main window's, or a project window's. */
const windowKey = (name: string) => (WINDOW_PROJECT ? `${name}:${WINDOW_PROJECT}` : name);
/** What each window had selected, so a relaunch opens on the page you left: the row each of
 *  Sessions, PRs, Todo and Kanban showed, by view (`keptSelection`), and in Schedules the schedule
 *  and the session under it. One that's gone by then is passed over as a stale pick is, for the
 *  list's first. */
const SELECTED_KEY = windowKey('codealong.selected');
export const SCHEDULE_KEY = windowKey('codealong.schedule');
export const SCHEDULE_SESSION_KEY = windowKey('codealong.scheduleSession');
/** The views whose panel shows the row selected in their list. */
const LISTS: ReadonlySet<View> = new Set<View>(['sessions', 'prs', 'todo', 'kanban']);
const NONE_KEPT: Record<string, string> = {};

/** The row `view` showed selected when this window last had it, for the window to open on. */
export const keptSelection = (view: View): string | null => readStored(SELECTED_KEY, textByName, NONE_KEPT)[view] ?? null;

/**
 * Keeps `shown`, the row `view` shows selected, for the next launch: each view its own, and the row
 * its panel shows rather than the key picked, which can be another view's (a todo picked before
 * going to Sessions) or a row since gone, either of which shows the list's first instead.
 */
export function useKeepSelection(view: View, shown: string | undefined): void {
  useEffect(() => {
    if (shown === undefined || !LISTS.has(view)) return;
    const kept = readStored(SELECTED_KEY, textByName, NONE_KEPT);
    if (kept[view] !== shown) writeStored(SELECTED_KEY, textByName, { ...kept, [view]: shown });
  }, [view, shown]);
}

const PROJECT_KEY = 'codealong.project';
const VIEW_KEY = 'codealong.view';
const BOARD_LAYOUT_KEY = 'codealong.boardLayout';
/** Whether boards were on (`[experimental] boards`) when the window last had the board. */
const BOARDS_ON_KEY = 'codealong.boardsOn';
/** Whether dashboards were on (`[experimental] dashboards`) when the window last had the board. */
const DASHBOARDS_ON_KEY = 'codealong.dashboardsOn';
/** Whether the Queue page was (`[experimental] queue`). */
const QUEUE_ON_KEY = 'codealong.queueOn';
const QUEUE_ROWS_KEY = 'codealong.queueRows';
const AGE_KEY = 'codealong.age';
const SESSION_SORT_KEY = 'codealong.sessionSort';
const SESSION_ROWS_KEY = 'codealong.sessionRows';
const SESSION_GROUP_KEY = 'codealong.sessionGroup';
const SESSION_STARTED_KEY = 'codealong.sessionStarted';
const PR_GROUP_KEY = 'codealong.prGroup';
const TODO_GROUP_KEY = 'codealong.todoGroup';
const PR_ROWS_KEY = 'codealong.prRows';
const PR_SORT_KEY = 'codealong.prSort';
const PR_TAB_KEY = 'codealong.prTab';
const TODO_SORT_KEY = 'codealong.todoSort';
const TODO_ROWS_KEY = 'codealong.todoRows';
const SCHEDULE_SORT_KEY = 'codealong.scheduleSort';
const SCHEDULE_GROUP_KEY = 'codealong.scheduleGroup';
const SCHEDULE_ROWS_KEY = 'codealong.scheduleRows';
const SIDEBAR_WIDTH_KEY = 'codealong.sidebarWidth';
const SIDEBAR_COLLAPSED_KEY = 'codealong.sidebarCollapsed';
const BOARD_PANEL_HIDDEN_KEY = 'codealong.boardPanelHidden';
const INSPECTOR_WIDTH_KEY = 'codealong.inspectorWidth';
const PR_PANEL_WIDTH_KEY = 'codealong.prPanelWidth';
const TODO_PANEL_WIDTH_KEY = 'codealong.todoPanelWidth';
const SESSION_PANEL_WIDTH_KEY = 'codealong.sessionPanelWidth';
const SCHEDULE_PANEL_WIDTH_KEY = 'codealong.schedulePanelWidth';
const SESSION_PANEL_MAX_KEY = 'codealong.sessionPanelMax';
const PR_PANEL_MAX_KEY = 'codealong.prPanelMax';
const HELPERS_SHOWN_KEY = 'codealong.helpersShown';

// How each remembered choice is read back: one of the ids it can be, else the default. A window
// left on the Worktrees view, which Sessions grouped by worktree took the place of, opens on
// Sessions, grouped by worktree until you pick otherwise (`sessionGroup`).
const VIEW_STORED = oneOf(VIEWS.map((v) => v.id));
const LAYOUT_STORED = oneOf<BoardLayout>(['kanban', 'canvas']);
const CANVAS_MODE_STORED = oneOf<CanvasMode>(['board', 'working-set']);
const AGE_STORED = oneOf(AGES.map((a) => a.id));
const SORT_STORED = oneOf(SESSION_SORTS.map((o) => o.id));
const PR_SORT_STORED = oneOf(PR_SORTS.map((o) => o.id));
const PR_TAB_STORED = oneOf(PR_TABS.map((o) => o.id));
const TODO_SORT_STORED = oneOf(TODO_SORTS.map((o) => o.id));
const SCHEDULE_SORT_STORED = oneOf(SCHEDULE_SORTS.map((o) => o.id));
const SCHEDULE_GROUP_STORED = oneOf(SCHEDULE_GROUPS.map((o) => o.id));
const ROWS_STORED = oneOf(SESSION_ROWS.map((o) => o.id));
const GROUP_STORED = oneOf(SESSION_GROUPS.map((o) => o.id));
const PR_GROUP_STORED = oneOf(PR_GROUPS.map((o) => o.id));
const STARTED_STORED = oneOf(STARTED_PLACES.map((o) => o.id));

/** Whether an experiment is on, as the board says (`said`), and until the board comes, as this
 *  window last saw it: so it opens as it was left, with no view coming or going in the sidebar as
 *  the board comes. */
function useExperiment(key: string, said: boolean | null): boolean {
  const [seen, setSeen] = useStored(key, flag, false);
  useEffect(() => {
    if (said !== null) setSeen(said);
  }, [said, setSeen]);
  return said ?? seen;
}

/** All persisted main-window layout, view, sort, group, and panel-size preferences. */
export function useMainPrefs(said: { boards?: boolean; dashboards?: boolean; queue?: boolean } | null, resolveProject: (picked: string | null) => string) {
  // A project window keeps its choice to itself; the main window's is remembered.
  const [project, setProject] = useStored(WINDOW_PROJECT ? null : PROJECT_KEY, asText, WINDOW_PROJECT);
  const [storedView, setView] = useStored<View>(VIEW_KEY, VIEW_STORED, 'sessions');
  // Boards are an experiment, off until Settings › Experimental turns them on: till then the
  // Board view isn't among the views, its keys go nowhere, and one remembered from when they were
  // on shows Sessions. Dashboards and the Queue page likewise.
  const boardsOn = useExperiment(BOARDS_ON_KEY, said ? !!said.boards : null);
  const dashboardsOn = useExperiment(DASHBOARDS_ON_KEY, said ? !!said.dashboards : null);
  const queueOn = useExperiment(QUEUE_ON_KEY, said ? !!said.queue : null);
  const scope = resolveProject(project);
  const views = viewsFor({ boards: boardsOn, dashboards: dashboardsOn, queue: queueOn, team: !!scope && scope !== 'Elsewhere' });
  const view: View = views.some((v) => v.id === storedView) ? storedView : 'sessions';
  // The Board view's layout the sidebar's Board goes back to: the last one shown, defaulting to Map.
  const [lastLayout, setLastLayout] = useStored<BoardLayout>(BOARD_LAYOUT_KEY, LAYOUT_STORED, 'canvas');
  useEffect(() => {
    if (view === 'kanban' || view === 'canvas') setLastLayout(view);
  }, [view, setLastLayout]);
  const [canvasMode, setCanvasMode] = useStored<CanvasMode>('codealong:canvas-mode', CANVAS_MODE_STORED, 'working-set');
  const [age, setAge] = useStored<Age>(AGE_KEY, AGE_STORED, 'all');

  // Panel widths as you last dragged them. The PR panel has its own: it starts out wider.
  const [sidebarWidth, setSidebarWidth] = usePanelWidth(SIDEBAR_WIDTH_KEY);
  const [inspectorWidth, setInspectorWidth] = usePanelWidth(INSPECTOR_WIDTH_KEY);
  const [prPanelWidth, setPrPanelWidth] = usePanelWidth(PR_PANEL_WIDTH_KEY);
  const [todoPanelWidth, setTodoPanelWidth] = usePanelWidth(TODO_PANEL_WIDTH_KEY);
  const [sessionPanelWidth, setSessionPanelWidth] = usePanelWidth(SESSION_PANEL_WIDTH_KEY);
  const [schedulePanelWidth, setSchedulePanelWidth] = usePanelWidth(SCHEDULE_PANEL_WIDTH_KEY);

  // The sidebar folds to a rail of the views and Team's people (⌃⌘S), and stays as you left it. It
  // starts folded: the list gets the room.
  const normalSidebar = useStored(SIDEBAR_COLLAPSED_KEY, flag, true);
  const teamSidebar = useStored('codealong.team-sidebar-collapsed', flag, false);
  const [sideCollapsed, setSideCollapsed] = view === 'team' ? teamSidebar : normalSidebar;
  const toggleSidebar = useCallback(() => setSideCollapsed((c) => !c), [setSideCollapsed]);
  const [boardPanelHidden, setBoardPanelHidden] = useStored(BOARD_PANEL_HIDDEN_KEY, flag, false);
  // A session's panel in Sessions can take the whole window (⇧⌘F), for working through sessions one
  // after another with the list out of the way; it stays as you left it.
  const [panelMax, setPanelMax] = useStored(SESSION_PANEL_MAX_KEY, flag, false);
  const togglePanelMax = useCallback(() => setPanelMax((m) => !m), [setPanelMax]);
  // A PR's panel in PRs can too, for reading its description and its diffs at the window's width;
  // apart from the session's, since each view is used for its own.
  const [prPanelMax, setPrPanelMax] = useStored(PR_PANEL_MAX_KEY, flag, false);
  const togglePrPanelMax = useCallback(() => setPrPanelMax((m) => !m), [setPrPanelMax]);
  // A panel taking the whole window hides the sidebar, folded or not, so there the sidebar's button
  // and ⌃⌘S give the list its place back with the sidebar open, rather than fold or unfold it unseen.
  const showSidebar = useCallback(() => {
    (view === 'prs' ? setPrPanelMax : setPanelMax)(false);
    setSideCollapsed(false);
  }, [view, setPanelMax, setPrPanelMax, setSideCollapsed]);
  const sidebarToggle = (maxed: boolean) => (maxed ? showSidebar : toggleSidebar);

  // The sessions whose finished helpers Sessions lists under them too, as their chip's
  // double-click left them; remembered across launches.
  const [helpersShownList, setHelpersShownList] = useStored(HELPERS_SHOWN_KEY, strings, [] as string[]);
  const helpersShown = useMemo(() => new Set(helpersShownList), [helpersShownList]);
  const toggleHelpers = useCallback((key: string) => setHelpersShownList((prev) => toggleShown(prev, key)), [setHelpersShownList]);

  // How Sessions orders the sessions that aren't pinned: by status, or the newest start first.
  const [sessionSort, setSessionSort] = useStored<SessionSort>(SESSION_SORT_KEY, SORT_STORED, 'status');
  // Whether Sessions lists a session another one's agent started under that one, or on its own.
  const [sessionStarted, setSessionStarted] = useStored<StartedPlace>(SESSION_STARTED_KEY, STARTED_STORED, 'apart');
  // Whether Sessions, PRs and Todo group by worktree or by repo, each as you left it.
  const [leftOnWorktrees] = useState(() => readStored(VIEW_KEY, asText, '') === 'worktrees');
  const [sessionGroup, setSessionGroup] = useStored<ListGroupBy>(SESSION_GROUP_KEY, GROUP_STORED, leftOnWorktrees ? 'worktree' : 'none');
  const [prGroup, setPrGroup] = useStored<PrGroupBy>(PR_GROUP_KEY, PR_GROUP_STORED, 'none');
  const [todoGroup, setTodoGroup] = useStored<ListGroupBy>(TODO_GROUP_KEY, GROUP_STORED, 'none');
  const [scheduleGroup, setScheduleGroup] = useStored<ScheduleGroupBy>(SCHEDULE_GROUP_KEY, SCHEDULE_GROUP_STORED, 'none');
  // How PRs, Todo, and Schedules order what isn't pinned or done.
  const [prSort, setPrSort] = useStored<PrSort>(PR_SORT_KEY, PR_SORT_STORED, 'status');
  const [prTab, setPrTab] = useStored<PrTab>(PR_TAB_KEY, PR_TAB_STORED, 'all');
  const [todoSort, setTodoSort] = useStored<TodoSort>(TODO_SORT_KEY, TODO_SORT_STORED, 'status');
  const [scheduleSort, setScheduleSort] = useStored<ScheduleSort>(SCHEDULE_SORT_KEY, SCHEDULE_SORT_STORED, 'next');
  // How much each row says in Queue, Sessions, PRs, Todo and Schedules: two lines, or one.
  const [queueLines, setQueueLines] = useStored<RowLines>(QUEUE_ROWS_KEY, ROWS_STORED, 'one');
  const [sessionLines, setSessionLines] = useStored<RowLines>(SESSION_ROWS_KEY, ROWS_STORED, 'one');
  const [prLines, setPrLines] = useStored<RowLines>(PR_ROWS_KEY, ROWS_STORED, 'one');
  const [todoLines, setTodoLines] = useStored<RowLines>(TODO_ROWS_KEY, ROWS_STORED, 'one');
  const [scheduleLines, setScheduleLines] = useStored<RowLines>(SCHEDULE_ROWS_KEY, ROWS_STORED, 'one');

  return {
    project, scope,
    setProject,
    setView,
    boardsOn,
    views,
    view,
    lastLayout,
    canvasMode,
    setCanvasMode,
    age,
    setAge,
    sidebarWidth,
    setSidebarWidth,
    inspectorWidth,
    setInspectorWidth,
    prPanelWidth,
    setPrPanelWidth,
    todoPanelWidth,
    setTodoPanelWidth,
    sessionPanelWidth,
    setSessionPanelWidth,
    schedulePanelWidth,
    setSchedulePanelWidth,
    sideCollapsed,
    setSideCollapsed,
    toggleSidebar,
    sidebarToggle,
    boardPanelHidden,
    setBoardPanelHidden,
    panelMax,
    setPanelMax,
    togglePanelMax,
    prPanelMax,
    setPrPanelMax,
    togglePrPanelMax,
    helpersShown,
    setHelpersShownList,
    toggleHelpers,
    sessionSort,
    setSessionSort,
    sessionStarted,
    setSessionStarted,
    leftOnWorktrees,
    sessionGroup,
    setSessionGroup,
    prGroup,
    setPrGroup,
    todoGroup,
    setTodoGroup,
    scheduleGroup,
    setScheduleGroup,
    prSort,
    setPrSort,
    prTab,
    setPrTab,
    todoSort,
    setTodoSort,
    scheduleSort,
    setScheduleSort,
    queueLines,
    setQueueLines,
    sessionLines,
    setSessionLines,
    prLines,
    setPrLines,
    todoLines,
    setTodoLines,
    scheduleLines,
    setScheduleLines,
  };
}
