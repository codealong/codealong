// The main window's center column: list toolbar (`ListBar`), device link banners, empty and
// loading states, canvas host, schedules view, and the active list (`KanbanView`, `TodoView`,
// `PrsView`, or `SessionsView`).

import { useMemo, useRef, type Dispatch, type MutableRefObject, type ReactNode, type RefObject, type SetStateAction } from 'react';
import { answerLink, archivedSessions, openUrl, type Reveal } from '../api';
import type { KanbanColumn } from '../boardKanban';
import { facetsOn, labelPick, onlyPick, prSessionsOf, type Facets } from '../boardLists';
import { openPrsBySession } from '../bots';
import { columnsOf, takesAll } from '../boards/model';
import { columnOf } from '../boards/rules';
import type { useBoardEdits } from '../boards/useBoardEdits';
import type { useBoards } from '../boards/useBoards';
import { cardActsOf } from '../canvas/cardActs';
import { showContextMenu } from '../contextMenu';
import type { DeviceFilter } from '../devices';
import { groupWords } from '../groups';
import { applyKanbanDrop, kanbanCardId } from '../kanban';
import { runsShownKey, sidesShownKey, type BoardRow, type Filter } from '../lanes';
import type { useMainPrefs } from '../mainPrefs';
import { AGES, FIND_IN, READING, saidView, VIEWS } from '../mainViews';
import type { SelectHow } from '../picks';
import type { usePins } from '../pins';
import { inProject } from '../quick';
import { scheduleOf, scheduleProject } from '../schedules';
import { SNOOZED_PINS, SNOOZED_PR_PINS, type useSectionFolds } from '../sectionFolds';
import type { TodoItem, useTodoStore } from '../todos';
import { sessionPin } from '../menus/shared';
import type { Board, DevicesView, Lane, Session, Theme } from '../types';
import { matchesDeviceFilter, type useArchivedSessions } from '../useArchivedSessions';
import type { useBoardLists } from '../useBoardLists';
import type { useListPicks } from '../useListPicks';
import type { useMainActions } from '../useMainActions';
import type { useMainCanvas } from '../useMainCanvas';
import { domId } from '../useMainReveal';
import type { usePrMenus } from '../usePrMenus';
import type { useSchedulesView } from '../useSchedulesView';
import type { useTodoView } from '../useTodoView';
import { BoardBar, BoardPanelToggle } from './BoardBar';
import { BoardEmpty } from './BoardEmpty';
import { CanvasHost } from './CanvasHost';
import type { GroupActs } from './Groups';
import { noteListMove } from './heldOrder';
import { KanbanView } from './KanbanView';
import { PeopleFilter } from './TeamSessions';
import { TodoScope } from './ProjectTeam';
import { byWords, ListBar, ListFind, ListTitle, ListTools, rowsSetting, ViewMenu, viewSetting, Whose } from './ListBar';
import { ListGlide } from './ListGlide';
import type { Drill } from './MainPanel';
import { snoozedPinsOf } from './PinnedSection';
import { ALL_PROJECTS } from './ProjectSwitcher';
import { PR_GROUPS, PR_ROWS, PR_SORTS, PR_TABS, PrsView, type PrRowItem } from './PrsView';
import { BoardPrs, Button, CheckBox, cx, Icon, Tabs } from './primitives';
import { PrBotsShown } from './PrBot';
import { PrsElsewhere } from './SessionPrs';
import { SCHEDULE_GROUPS, SCHEDULE_ROWS, SCHEDULE_SORTS, SchedulesView } from './SchedulesView';
import { SessionsBar, SessionsView } from './SessionsView';
import { startingMenu } from './StartingPanel';
import { Reading } from './Tip';
import type { useToasts } from './Toasts';
import { TODO_GROUPS, TODO_ROWS, TODO_SORTS, TodoComposer, TodoView } from './TodoView';
import { ViewFilters, type ViewFiltersProps } from './ViewFilters';

type Row = BoardRow | PrRowItem | TodoItem;

export interface MainBoardListProps {
  boardRef: RefObject<HTMLElement | null>;
  listRef: RefObject<HTMLDivElement | null>;
  searchRef: RefObject<HTMLInputElement | null>;
  prefs: ReturnType<typeof useMainPrefs>;
  lists: ReturnType<typeof useBoardLists>;
  archivedState: ReturnType<typeof useArchivedSessions>;
  boards: ReturnType<typeof useBoards>;
  boardEdits: ReturnType<typeof useBoardEdits>;
  mainCanvas: ReturnType<typeof useMainCanvas>;
  todoStore: ReturnType<typeof useTodoStore>;
  todoView: ReturnType<typeof useTodoView>;
  schedView: ReturnType<typeof useSchedulesView>;
  prMenus: ReturnType<typeof usePrMenus>;
  picks: ReturnType<typeof useListPicks>;
  mainActs: ReturnType<typeof useMainActions>;
  sectionFolds: ReturnType<typeof useSectionFolds>;
  sessionPins: ReturnType<typeof usePins>;
  prPins: ReturnType<typeof usePins>;
  maxed: boolean;
  loading: boolean;
  reading: boolean;
  prsComing: boolean;
  loadError: string | null;
  board: Board | null;
  devices: DevicesView | null;
  deviceFilter: DeviceFilter;
  now: number;
  theme: Theme;
  cutoff: number;
  query: string;
  setQuery: (q: string) => void;
  findShown: boolean;
  setFindOpen: (open: boolean) => void;
  textSearchBuilding: boolean;
  bayFilter: readonly Filter[];
  facets: Facets;
  setFacets: Dispatch<SetStateAction<Facets>>;
  filterChips: ReactNode;
  /** What narrows the view, for its View menu (ViewFilters.tsx). */
  viewFilters: ViewFiltersProps;
  selected: Row | null;
  setSelectedKey: Dispatch<SetStateAction<string | null>>;
  pressRow: (key: string, how: SelectHow) => void;
  open: (lane: Lane | null, targetId: string | null | undefined) => void;
  openRow: (row: Row | null) => void;
  setToast: (msg: string) => void;
  setTodoUndo: ReturnType<typeof useToasts>['setTodoUndo'];
  reveal: MutableRefObject<(r: Reveal) => void>;
  columnOpen: (c: KanbanColumn) => boolean;
  toggleColumn: (c: { id: string }) => void;
  groupActs: GroupActs;
  prGroupActs: GroupActs;
  todoGroupActs: GroupActs;
  scheduleGroupActs: GroupActs;
  focusBox: () => void;
  drill: Drill | null;
  setDrill: Dispatch<SetStateAction<Drill | null>>;
  showDonePrs: boolean;
  setShowDonePrs: (v: boolean) => void;
  showDoneTodos: boolean;
  setShowDoneTodos: (v: boolean) => void;
  showArchivedTodos: boolean;
  setShowArchivedTodos: (v: boolean) => void;
}

/** What adds to a list, at the end of its head, never a line
 *  of the list's own: New todo, which opens the box at the top of Todo, and
 *  New schedule. None over the other lists. */
function ListAdd({ view, onTodo, onSchedule }: { view: string; onTodo: () => void; onSchedule: () => void }) {
  if (view === 'todo')
    return (
      <Button variant="ghost" size="sm" icon="plus" className="ca-listbar-add" aria-label="New todo" title="New todo (N)" onClick={onTodo}>
        New todo
      </Button>
    );
  if (view !== 'schedules') return null;
  return (
    <Button variant="ghost" size="sm" icon="plus" className="ca-listbar-add" aria-label="New schedule" title="New schedule: a session it starts, or a message it sends, at the times you give it" onClick={onSchedule}>
      New schedule
    </Button>
  );
}

type Glided = Pick<MainBoardListProps, 'query' | 'bayFilter' | 'facets' | 'deviceFilter' | 'cutoff'> & {
  prefs: Pick<MainBoardListProps['prefs'], 'view' | 'sessionSort' | 'sessionGroup' | 'sessionStarted' | 'sessionLines' | 'prSort' | 'prGroup' | 'prLines' | 'prTab' | 'todoSort' | 'todoGroup' | 'todoLines'>;
  lists: { current: string; teammates: { picked: readonly string[] } } & Record<'sessionRows' | 'prVisible' | 'todoVisible', Rows> & Record<'sessionSecs' | 'prSecs' | 'todoSecs', readonly { id: string; rows: Rows }[]>;
};
type Rows = readonly { key: string }[];

/** What the list's rows glide by (ListGlide.tsx): the rows a view lists, in order, and which
 *  heading each is under, as one can go to the next without passing another; and what you chose to
 *  see there and how. The Kanban's columns scroll each on its own, so its cards don't. */
export function glideOf({ prefs, lists, query, bayFilter, facets, deviceFilter, cutoff }: Glided): { order: string; scene: string } {
  const { view } = prefs;
  const [rows, heads] = view === 'sessions' ? [lists.sessionRows, lists.sessionSecs] : view === 'prs' ? [lists.prVisible, lists.prSecs] : view === 'todo' ? [lists.todoVisible, lists.todoSecs] : [[], []];
  const how = view === 'sessions' ? [prefs.sessionSort, prefs.sessionGroup, prefs.sessionStarted, prefs.sessionLines, lists.teammates.picked] : view === 'prs' ? [prefs.prSort, prefs.prGroup, prefs.prLines, prefs.prTab] : [prefs.todoSort, prefs.todoGroup, prefs.todoLines];
  const keys = (list: Rows) => list.map((r) => r.key).join(' ');
  return {
    order: [...heads.map((h) => `${h.id}: ${keys(h.rows)}`), keys(rows)].join('\n'),
    scene: JSON.stringify([view, lists.current, query, how, bayFilter, facets, deviceFilter, cutoff]),
  };
}

export function MainBoardList(p: MainBoardListProps) {
  const scroller = useRef<HTMLDivElement>(null);
  const {
    boardRef,
    listRef,
    searchRef,
    prefs,
    lists,
    archivedState,
    boards,
    boardEdits,
    mainCanvas,
    todoStore,
    todoView,
    schedView,
    prMenus,
    picks,
    mainActs,
    sectionFolds,
    sessionPins,
    prPins,
    maxed,
    loading,
    reading,
    prsComing,
    loadError,
    board,
    devices,
    deviceFilter,
    now,
    theme,
    cutoff,
    query,
    setQuery,
    findShown,
    setFindOpen,
    textSearchBuilding,
    bayFilter,
    facets,
    setFacets,
    filterChips,
    viewFilters,
    selected,
    setSelectedKey,
    pressRow,
    open,
    openRow,
    setToast,
    setTodoUndo,
    reveal,
    columnOpen,
    toggleColumn,
    groupActs,
    prGroupActs,
    todoGroupActs,
    scheduleGroupActs,
    focusBox,
    drill,
    setDrill,
    showDonePrs,
    setShowDonePrs,
    showDoneTodos,
    setShowDoneTodos,
    showArchivedTodos,
    setShowArchivedTodos,
  } = p;

  const {
    view,
    age,
    canvasMode,
    boardPanelHidden,
    setBoardPanelHidden,
    helpersShown,
    toggleHelpers,
    sessionSort,
    setSessionSort,
    sessionGroup,
    setSessionGroup,
    leftOnWorktrees,
    sessionStarted,
    setSessionStarted,
    sessionLines,
    setSessionLines,
    prTab,
    setPrTab,
    prSort,
    setPrSort,
    prGroup,
    setPrGroup,
    prLines,
    setPrLines,
    todoSort,
    setTodoSort,
    todoGroup,
    setTodoGroup,
    todoLines,
    setTodoLines,
    scheduleSort,
    setScheduleSort,
    scheduleGroup,
    setScheduleGroup,
    scheduleLines,
    setScheduleLines,
  } = prefs;
  const {
    current,
    laneById,
    hasSessions,
    leadListed,
    botFaceRows,
    botsShown,
    botsListed,
    listeningRows,
    pinnedRows,
    asleepPinRows,
    topHelpers,
    botFamilies,
    sessionSecs,
    groupedSecs,
    archivedItems,
    todosFor,
    helpersOf,
    runsOf,
    sidesOf,
    sideGlancesOf,
    saidOf,
    prRowOf,
    prRows,
    githubPrs,
    prCounts,
    pinnedPrRows,
    asleepPrPinRows,
    prSecs,
    groupedPrs,
    labelById,
    projectTodos,
    todoItems,
    todoSecs,
    groupedTodos,
    kanbanCols,
    subjects,
  } = lists;
  const shownBoard = boards.board;
  const {
    boardProject,
    barLayout: boardBarLayout,
    pickBoardLayout,
    startWorkingSetBoard,
    shown: canvasShown,
    canvas,
    entities: canvasEntities,
    holds,
    applyBoard,
    focus: canvasFocus,
    consumeFocus: consumeCanvasFocus,
    keys: canvasKeys,
    setSelection: setCanvasSelection,
    selCtrl: canvasSelCtrl,
    matches: canvasMatches,
    fit: canvasFit,
  } = mainCanvas;
  const { boardMenu, setBoardEdit, columnMenu, setColumnEdit } = boardEdits;
  const { sessionMenu, sessionMenuSpec, laneMenuSpec, showPrOf, kanbanActs, showSideOf, helperActions, movedByKey, botStartersByKey, showSessionFromPanel } = mainActs;
  const { pickedKeys, pickedRows, selectTodoRow, clearPick: clearTodoPick, pickMenu, pickMenuSpec, todoMenu, todoMenuSpec, moveTodo, showTodo } = todoView;
  const { scheduleListed, shownHarnessSchedules, shownUnread, selectedKey, scheduleSessionShown, sessionTitle, showFinished, setShowFinished, setScheduleId, setScheduleSession, openHarness, setScheduleEdit, scheduleMenu, newSchedule } = schedView;
  const { prMenu, prMenuSpec, prChipMenu } = prMenus;
  const botKeys = useMemo(() => botsListed.map((r) => r.session.key), [botsListed]);
  // A session on another of your Macs has the PRs that Mac says it worked on, as the PRs view does.
  const prsElsewhere = prSessionsOf(devices);
  const sessionOpenPrs = useMemo(() => openPrsBySession(board?.prs ?? [], board?.lanes ?? [], botFaceRows, board?.bots ?? [], prsElsewhere), [board?.prs, board?.lanes, botFaceRows, board?.bots, prsElsewhere]);
  const prsByUrl = useMemo(() => new Map((board?.prs ?? []).map((p) => [p.url.toLowerCase(), p])), [board?.prs]);


  // The box that adds a todo: at the top of the Todo view, and of the column of a board's Kanban
  // a new todo lands in. On a board that doesn't take everything, a new todo is put on it.
  const composerColumn = useMemo(() => {
    const fresh = { card: 'todo:', ref: 'todo' as const, title: '', activity: now, stage: 'todo' as const, statuses: [], labels: (facets.labels ?? []).slice(0, 1), repos: [], accounts: [] };
    return shownBoard ? columnOf(fresh, columnsOf(shownBoard), undefined, now) : null;
  }, [shownBoard, facets.labels, now]);
  // A todo made on a board's Kanban is in the board's project, which under All projects may not be the window's.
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
      onLeave={todoView.closeComposer}
    />
  );

  // What a card on the canvas does (canvas/cardActs.ts): opened where it lives, as a double-click on
  // its row would, and its right-click menu, the one its row has in the other views.
  const { openCard, cardMenu, multiCardMenu, resolveCardMenu, resolveMultiCardMenu } = cardActsOf({
    canvasEntities,
    archivedByKey: mainCanvas.canvasArchivedByKey,
    resolveArchived: async (keys) => {
      const page = await archivedSessions({ keys });
      const m = new Map<string, { lane: Lane; session: Session }>();
      for (const e of page.items) {
        if (!matchesDeviceFilter(e.session.key, deviceFilter)) continue;
        if (!inProject(e.lane, mainCanvas.boardProject)) continue;
        if (!m.has(e.session.key)) m.set(e.session.key, { lane: e.lane, session: e.session });
      }
      return m;
    },
    todoItems,
    open,
    openRow,
    setToast,
    laneMenuSpec,
    sessionMenuSpec,
    todoMenuSpec,
    prMenuSpec,
    prRowOf,
    sessionsMenuSpec: picks.batch.sessionsMenuSpec,
    lanesMenuSpec: picks.batch.lanesMenuSpec,
    prsMenuSpec: picks.batch.prsMenuSpec,
    todosMenuSpec: pickMenuSpec,
    showTodo,
  });

  // What the page is and how many it lists, as the sidebar counts them; a board's is its own name
  // (BoardBar.tsx).
  const counted: Partial<Record<string, number | string>> = { sessions: lists.shownSessionCount, prs: lists.openPrCount, todo: lists.openTodoCount, schedules: schedView.activeCount };
  const title = view in counted ? { label: VIEWS.find((v) => v.id === view)?.label, count: counted[view] } : null;

  const list = (
    // Where you are for the finds (findKeys.ts): ⌘F starts here, and ⌥⌘F filters the list from here, but not while a panel takes the whole window.
    <main ref={boardRef} className={cx('ca-board', view === 'canvas' && 'is-canvas', view === 'kanban' && 'is-kanban')} aria-label={VIEWS.find((v) => v.id === view)?.label} data-find={maxed ? undefined : 'window'}>
      {/* One strip in every view, so the find keeps the keyboard as the view changes under it. */}
      {!loading && (view === 'sessions' || view === 'prs' || view === 'todo' || view === 'schedules' || ((view === 'kanban' || view === 'canvas') && shownBoard) || findShown) && (
        <ListBar>
          {(view === 'kanban' || view === 'canvas') && shownBoard && (
            <BoardBar board={shownBoard} project={shownBoard.project !== current ? shownBoard.project : null} layout={boardBarLayout} labels={todoStore.labels} onLayout={pickBoardLayout} onMenu={() => boardMenu()} onEdit={() => setBoardEdit({ board: shownBoard })} />
          )}
          {title && <ListTitle count={title.count}>{title.label}</ListTitle>}
          {findShown && (
            <ListFind
              inputRef={searchRef}
              value={query}
              onChange={setQuery}
              placeholder={FIND_IN[saidView(view, canvasMode)]}
              onLeave={() => setFindOpen(false)}
              onClose={() => {
                setQuery('');
                setFindOpen(false);
              }}
            />
          )}
          {view === 'prs' && (
            <Whose label="Whose PRs">
              <Tabs
                className="ca-listtabs"
                label="Whose PRs"
                idBase="ca-prtabs"
                tabs={PR_TABS.map((t) => ({ ...t, count: prCounts[t.id] || null, title: prCounts[t.id] ? `${t.title}. ${prCounts[t.id]} ${prCounts[t.id] === 1 ? 'needs' : 'need'} you` : t.title }))}
                value={prTab}
                onPick={setPrTab}
              />
            </Whose>
          )}
          {view === 'sessions' && <PeopleFilter team={lists.teammates} />}
          {(view === 'kanban' || view === 'canvas') && shownBoard && (
            <ListTools label="What the board shows">
              <ViewMenu label="What the board shows" settings={[]} filters={<ViewFilters {...viewFilters} />} />
            </ListTools>
          )}
          {view === 'sessions' && (
            <SessionsBar
              sort={sessionSort}
              onSort={setSessionSort}
              group={sessionGroup}
              plainGroup={leftOnWorktrees ? 'worktree' : 'none'}
              onGroup={setSessionGroup}
              started={sessionStarted}
              onStarted={setSessionStarted}
              lines={sessionLines}
              onLines={setSessionLines}
              panel={
                <>
                  <ViewFilters {...viewFilters} />
                  <ArchivedBotsToggle checked={lists.showArchivedBots} onChange={mainActs.showArchivedBots} unfold={sectionFolds.unfold} />
                </>
              }
            />
          )}
          {view === 'prs' && (
            <ListTools label="How PRs are listed">
              <ViewMenu
                label="How PRs are listed"
                settings={[viewSetting('Sort', PR_SORTS, prSort, 'status', setPrSort, byWords), viewSetting('Group', PR_GROUPS, prGroup, 'none', setPrGroup, groupWords), rowsSetting(PR_ROWS, prLines, setPrLines)]}
                filters={<ViewFilters {...viewFilters} />}
              />
            </ListTools>
          )}
          {view === 'todo' && (
            <ListTools label="How Todo is listed">
              <ViewMenu
                label="How Todo is listed"
                settings={[viewSetting('Sort', TODO_SORTS, todoSort, 'status', setTodoSort, byWords), viewSetting('Group', TODO_GROUPS, todoGroup, 'none', setTodoGroup, groupWords), rowsSetting(TODO_ROWS, todoLines, setTodoLines)]}
                filters={<ViewFilters {...viewFilters} />}
              />
            </ListTools>
          )}
          {view === 'schedules' && (
            <ListTools label="How Schedules is listed">
              <ViewMenu
                label="How Schedules is listed"
                settings={[viewSetting('Sort', SCHEDULE_SORTS, scheduleSort, 'next', setScheduleSort, byWords), viewSetting('Group', SCHEDULE_GROUPS, scheduleGroup, 'none', setScheduleGroup, groupWords), rowsSetting(SCHEDULE_ROWS, scheduleLines, setScheduleLines)]}
                filters={<ViewFilters {...viewFilters} />}
              />
            </ListTools>
          )}
          <ListAdd view={view} onTodo={todoView.openComposer} onSchedule={newSchedule} />
          {/* Last, as in the team's own todos, so it's in one place as you go between the two. */}
          {view === 'todo' && <TodoScope />}
          {(view === 'kanban' || view === 'canvas') && shownBoard && <BoardPanelToggle open={!boardPanelHidden} onToggle={() => setBoardPanelHidden((h) => !h)} />}
          {view !== 'schedules' && filterChips}
        </ListBar>
      )}
      <div ref={scroller} className="ca-board-body" onPointerMove={noteListMove}>
        {devices?.asks.map((a) => (
          <div key={a.key} className="ca-device-banner" role="alert">
            <Icon name="device-desktop" size={14} />
            <span>
              <b>{a.name}</b> wants to link with this device. Link only if it shows <span className="ca-device-code">{a.code}</span>.
            </span>
            <Button size="sm" variant="primary" onClick={() => void answerLink(a.key, true).catch((e: unknown) => setToast(String(e)))}>
              Link
            </Button>
            <Button size="sm" onClick={() => void answerLink(a.key, false).catch((e: unknown) => setToast(String(e)))}>
              Not now
            </Button>
          </div>
        ))}
        {board && !board.loading && view === 'prs' && prRows.length === 0 && !prsComing && (
          <div className="ca-board-empty">
            {query
              ? `No PRs in ${current} match “${query}”.`
              : githubPrs === 'failing'
                ? `PRs can't be read: ${board.notices.find((n) => n.key === 'github')?.title ?? "GitHub didn't answer"}.`
                : 'No PRs here right now.'}
          </div>
        )}
        {loadError && <div className="ca-board-empty">{loadError}</div>}
        {/* One reading from launch until the PRs view has its PRs, so its tip carries on through. */}
        {reading && <Reading what={loading ? READING[view] : 'Reading PRs from GitHub…'} place={view === 'prs' ? 'pr' : 'board'} className="ca-board-loading" server={loading} />}
        {board && !board.loading && view === 'sessions' && !hasSessions && (
          <div className="ca-board-empty">
            {query
              ? `No sessions in ${current} match “${query}”${textSearchBuilding ? ' yet: Codealong is still reading what recent sessions said' : ''}.`
              : bayFilter.length > 0 || facetsOn(facets, view).length > 0
                ? 'No sessions here right now.'
                : !lists.teammates.mine
                  ? 'None of their shared sessions are listed here.'
                  : cutoff > 0
                  ? `No sessions ${AGES.find((a) => a.id === age)?.title.toLowerCase()}.`
                  : 'No sessions in the last 14 days.'}
          </div>
        )}
        {(view === 'kanban' || view === 'canvas') && !loading && boards.read && !shownBoard && <BoardEmpty project={current} error={boards.error} onNew={() => setBoardEdit({ board: null })} onWorkingSet={startWorkingSetBoard} />}
        {canvasShown && board && shownBoard && (
          <CanvasHost
            mode={canvasMode}
            board={shownBoard}
            doc={canvas.doc}
            update={canvas.update}
            entities={canvasEntities}
            holds={holds}
            schedules={board.schedules ?? []}
            prs={board.prs}
            onTakeOff={(cards) => void applyBoard({ op: 'remove', id: shownBoard.id, cards })}
            onPutOn={(cards) => void applyBoard({ op: 'add', id: shownBoard.id, cards })}
            onSettings={() => setBoardEdit({ board: shownBoard })}
            labels={labelById}
            todos={todoStore.todos}
            now={now}
            terminal={board.apps.terminal}
            theme={theme}
            project={current}
            focus={canvasFocus}
            onFocused={consumeCanvasFocus}
            onOpen={openCard}
            onShowPr={showPrOf}
            onShowSchedule={(id) => reveal.current({ kind: 'schedule', id })}
            menuFor={cardMenu}
            multiMenuFor={multiCardMenu}
            resolveMenuFor={resolveCardMenu}
            resolveMultiMenuFor={resolveMultiCardMenu}
            onToast={setToast}
            onUndo={(message, undo, icon) => setTodoUndo({ message, undo, icon })}
            keys={canvasKeys}
            onSelect={setCanvasSelection}
            selectionControl={canvasSelCtrl}
            query={query}
            filtering={!!query.trim() || bayFilter.length > 0 || facetsOn(facets, 'canvas').length > 0}
            matches={canvasMatches}
            fitMatches={canvasFit}
          />
        )}
        {view === 'schedules' && board && !loading && (
          <SchedulesView
            listing={scheduleListed}
            groupActs={scheduleGroupActs}
            sort={scheduleSort}
            slim={scheduleLines === 'one'}
            harnessItems={shownHarnessSchedules}
            unreadItems={shownUnread}
            problem={board.schedulesProblem ?? undefined}
            now={now}
            selectedId={selectedKey}
            sessionShown={!!scheduleSessionShown}
            sessionTitle={sessionTitle}
            botName={(id) => board.bots?.find((b) => b.id === id)?.name ?? null}
            projectOf={(s) => scheduleProject(s, board.lanes, board.bots)}
            showFinished={showFinished}
            onToggleFinished={() => setShowFinished(!showFinished)}
            // A press on the row whose panel shows a worktree, or a session, in its place brings its own back.
            onSelect={(id) => {
              pressRow(`schedule:${id}`, 'one');
              setScheduleId(id);
              setScheduleSession(null);
            }}
            onOpenHarness={openHarness}
            onEdit={(item) => setScheduleEdit(scheduleOf(item))}
            onMenu={scheduleMenu}
          />
        )}
        {view !== 'canvas' && view !== 'schedules' && !(view === 'kanban' && !shownBoard) && !loading && (
          <div
            role="listbox"
            // The PRs' tabs control the list they show.
            id={view === 'prs' ? `ca-prtabs-${prTab}` : undefined}
            aria-label={view === 'sessions' ? 'Sessions' : view === 'prs' ? 'Pull requests' : view === 'todo' ? 'Todos' : 'Todos and sessions'}
            aria-activedescendant={selected ? domId(selected) : undefined}
            aria-multiselectable
            tabIndex={0}
            ref={listRef}
            className="ca-board-list"
            data-drag-list
          >
            <ListGlide list={listRef} scroller={scroller} {...glideOf(p)}>
            {view === 'kanban' && board && shownBoard && (
              <KanbanView
                columns={kanbanCols}
                todos={todoStore.todos}
                now={now}
                selectedKey={selected?.key ?? null}
                picked={picks.sessions.keys.size > 0 ? picks.sessions.keys : pickedKeys}
                domId={domId}
                open={columnOpen}
                onFold={toggleColumn}
                onColumnMenu={columnMenu}
                onAddColumn={() => setColumnEdit({ column: null })}
                onSelect={(c, how) => {
                  pressRow(c.key, how);
                  if (c.kind === 'todo') {
                    picks.sessions.clear();
                    return selectTodoRow(c, how);
                  }
                  clearTodoPick();
                  picks.sessions.select(c, how);
                }}
                onOpen={(c) => {
                  if (c.kind === 'todo') selectTodoRow(c, 'one');
                  else picks.sessions.select(c, 'one');
                  openRow(c);
                }}
                onContextMenu={(c) => {
                  if (c.kind === 'todo' && pickedKeys.has(c.key)) pickMenu(pickedRows);
                  else if (c.kind === 'agent' && picks.sessions.keys.has(c.key)) picks.sessions.menu();
                  else if (c.kind === 'todo') todoMenu(c);
                  else sessionMenu(c.lane, c.session, 'session');
                }}
                onShowPr={(pr, c) => showPrOf(pr, { key: c.key, select: () => setSelectedKey(c.key) })}
                onOpenPr={(pr) => openUrl(pr.url).catch((e: unknown) => setToast(String(e)))}
                onDrop={(c, drop) => applyKanbanDrop(c, drop, kanbanActs, shownBoard.placed?.[kanbanCardId(c)] ?? null)}
                dropContext={{ columns: columnsOf(shownBoard), placed: shownBoard.placed, subjects, todos: todoStore.todos, prs: board.prs, now }}
                canReorder
                composerColumn={composerColumn}
                hints={board.decisions?.todos ? board.todoHints : undefined}
                composer={todoComposer}
              />
            )}
            {view === 'todo' && board && (
              <TodoView
                sections={todoSecs}
                groups={groupedTodos}
                groupActs={todoGroupActs}
                todos={todoStore.todos}
                sort={todoSort}
                lines={todoLines}
                now={now}
                selectedKey={selected?.key ?? null}
                picked={pickedKeys}
                domId={domId}
                canReorder={todoSort === 'status' && todoGroup === 'none'}
                onSelect={(r, how) => {
                  pressRow(r.key, how);
                  selectTodoRow(r, how);
                }}
                onOpen={(r) => {
                  selectTodoRow(r, 'one');
                  openRow(r);
                }}
                onContextMenu={(r) => {
                  // On one of the todos picked, the menu is for all of them; on another, for that
                  // one, and the selection stays where it was.
                  if (pickedKeys.has(r.key)) {
                    pickMenu(pickedRows);
                    return;
                  }
                  todoMenu(r);
                }}
                onOpenSession={(lane, session) => open(lane, session.openTarget)}
                onShowPr={(pr, r) => showPrOf(pr, { key: r.key, select: () => selectTodoRow(r, 'one') })}
                onOpenPr={(pr) => openUrl(pr.url).catch((e: unknown) => setToast(String(e)))}
                onFilterLabel={(l) => setFacets((f) => onlyPick(f, 'labels', l.id))}
                onMove={moveTodo}
                hints={board.decisions?.todos ? board.todoHints : undefined}
                showDone={showDoneTodos}
                onToggleDone={() => setShowDoneTodos(!showDoneTodos)}
                showArchived={showArchivedTodos}
                onToggleArchived={() => setShowArchivedTodos(!showArchivedTodos)}
                composer={todoComposer}
                adding={todoView.composerOpen}
                empty={
                  projectTodos.length === 0
                    ? 'No todos yet. Add work you mean to hand an agent: a title, labels, screenshots. When it’s time, start a session from it, and the session is linked to it.'
                    : query
                      ? `No todos in ${current} match “${query}”.`
                      : 'No todos here right now.'
                }
              />
            )}
            {view === 'prs' && (
              <PrsView
                pinned={pinnedPrRows}
                snoozedPins={snoozedPinsOf(asleepPrPinRows, (r) => ({ name: r.pr.title, snooze: r.pr }), !sectionFolds.isFolded(SNOOZED_PR_PINS), sectionFolds.toggleFor(SNOOZED_PR_PINS), now)}
                onPlacePinned={(key, index) => prPins.place(pinnedPrRows.map((r) => r.pr.key), key, index)}
                onUnpin={prPins.remove}
                sections={prSecs}
                groups={groupedPrs}
                groupActs={prGroupActs}
                sort={prSort}
                onShowRepo={(slug) => setFacets((f) => onlyPick(f, 'repos', slug))}
                lines={prLines}
                now={now}
                selectedKey={selected?.key ?? null}
                picked={picks.prs.keys}
                domId={domId}
                showDone={showDonePrs}
                onToggleDone={() => setShowDonePrs(!showDonePrs)}
                onSelect={(r, how) => {
                  pressRow(r.key, how);
                  picks.prs.select(r, how);
                }}
                onOpen={(r) => {
                  picks.prs.select(r, 'one');
                  openRow(r);
                }}
                onOpenSession={(lane, session) => open(lane, session.openTarget)}
                // On one of the PRs picked, the menu is for all of them.
                onContextMenu={(r) => (picks.prs.keys.has(r.key) ? picks.prs.menu() : prMenu(r))}
              />
            )}
            {view === 'sessions' && (
              <SessionsView
                orchestrators={leadListed}
                searching={!!query}
                bots={botFaceRows}
                botsShown={botsShown}
                onBotsShown={mainActs.showBots}
                botKeys={botKeys}
                onPlaceBot={mainActs.moveBot}
                listening={listeningRows}
                pinned={pinnedRows}
                snoozedPins={snoozedPinsOf(asleepPinRows, (r) => ({ name: r.session.title, snooze: r.session }), !sectionFolds.isFolded(SNOOZED_PINS), sectionFolds.toggleFor(SNOOZED_PINS), now)}
                topHelpers={topHelpers}
                botFamilies={botFamilies}
                sections={sessionSecs}
                groups={groupedSecs}
                groupActs={groupActs}
                sort={sessionSort}
                lines={sessionLines}
                now={now}
                selectedKey={selected?.key ?? null}
                picked={picks.sessions.keys}
                domId={domId}
                onSelect={(r, how) => {
                  pressRow(r.key, how);
                  picks.worktrees.clear();
                  picks.sessions.select(r, how);
                  if (how === 'one') focusBox();
                }}
                onOpen={(r) => {
                  picks.sessions.select(r, 'one');
                  openRow(r);
                }}
                onContextMenu={(r) => {
                  // On one of the sessions picked, the menu is for all of them; on another, for
                  // that one, and the selection stays where it was.
                  if (picks.sessions.keys.has(r.key)) picks.sessions.menu();
                  else sessionMenu(r.lane, r.session, 'session');
                }}
                prsFor={(key) => sessionOpenPrs.get(key)}
                onPrMenu={(r, pr) => prChipMenu(r.lane, pr)}
                onPrShow={(r, pr) => showPrOf(pr, { key: r.key, select: () => picks.sessions.select(r, 'one') })}
                onPrOpen={(_r, pr) => void openUrl(pr.url).catch((e: unknown) => setToast(String(e)))}
                onPlacePinned={(key, index) => sessionPins.place(pinnedRows.map((r) => r.session.key), key, index)}
                pinnedKeys={sessionPins.set}
                onUnpin={sessionPins.remove}
                desktop={(r) => (r.lane.device || r.session.archived ? null : sessionPin(r.session))}
                archived={archivedItems}
                archivedDoneOnly={!!query && !sectionFolds.showArchived}
                archivedCount={lists.archivedTotal}
                archivedHasMore={archivedState.hasMore}
                archivedLoading={archivedState.loading}
                archivedLoadingMore={archivedState.loadingMore}
                archivedError={archivedState.error}
                onLoadMoreArchived={archivedState.loadMore}
                onRetryArchived={archivedState.retry}
                sectionFolded={sectionFolds.isFolded}
                sectionToggle={sectionFolds.toggleFor}
                todosFor={todosFor}
                helpersOf={helpersOf}
                helpersShown={helpersShown}
                onToggleHelpers={toggleHelpers}
                runsOf={runsOf}
                onToggleRuns={(key) => toggleHelpers(runsShownKey(key))}
                sidesOf={sidesOf}
                sideGlancesOf={sideGlancesOf}
                onToggleSides={(key) => toggleHelpers(sidesShownKey(key))}
                onShowSide={showSideOf}
                startingOf={(key) => board?.starting?.[key]}
                selectedStarting={drill?.kind === 'starting' ? Number(drill.key) : null}
                onShowStarting={(parent, st) => {
                  picks.worktrees.clear();
                  picks.sessions.select(parent, 'one');
                  setDrill({ from: parent.key, key: String(st.at), kind: 'starting' });
                }}
                onStartingMenu={(_parent, st) =>
                  void showContextMenu(startingMenu(st, () => setDrill((d) => (d?.kind === 'starting' && d.key === String(st.at) ? null : d)), setToast)).catch((e: unknown) => setToast(String(e)))
                }
                helperActions={helperActions}
                onShowTodo={showTodo}
                onFilterLabel={(l) => setFacets((f) => onlyPick(f, 'sessionLabels', labelPick(l)))}
                saidOf={saidOf}
                movedToOf={(key) => movedByKey.get(key)}
                startedByOf={(key) => botStartersByKey.get(key)}
                onShowBot={(b) => reveal.current({ kind: 'bot', id: b.id })}
                onShowSession={(home) => showSessionFromPanel(home.lane, home.session)}
              />
            )}
            </ListGlide>
          </div>
        )}
      </div>
    </main>
  );
  // A chip of a worktree's own PR says what the board knows of it (chips.tsx `BoardPrs`).
  return (
    <BoardPrs.Provider value={prsByUrl}>
      <PrsElsewhere.Provider value={prsElsewhere}>
        <PrBotsShown of={board?.prBots} onShow={(id) => reveal.current({ kind: 'bot', id })}>
          {list}
        </PrBotsShown>
      </PrsElsewhere.Provider>
    </BoardPrs.Provider>
  );
}

function ArchivedBotsToggle({ checked, onChange, unfold }: { checked: boolean; onChange: (show: boolean) => void; unfold: (id: string) => void }) {
  const toggle = (on: boolean) => {
    onChange(on);
    if (on) unfold('orchestrators');
  };
  return <label className="ca-check ca-show-archived-bots"><CheckBox checked={checked} onChange={toggle} />Show archived bots</label>;
}
