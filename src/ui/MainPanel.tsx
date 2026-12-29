// The panel on the right of the main window, as the view and its selection have it: a
// worktree's (Inspector), a session's with its conversation (SessionPanel), a new session waiting
// for its first prompt in its place (NewSession.tsx), or the sessions or
// worktrees picked together, a PR's, a todo's or the todos picked together, the canvas's selected
// card, or what to select. Any panel can show the worktree a chip or link shows in its place, and
// a session's, worktree's or todo's the PR its chip shows, with the way back (`drill`), the list
// staying as it was. A session a PR's or todo's panel lists shows in the peek beside the panel
// while the pointer rests on it (`peekFromPanel`), the list, its queue and the panel staying as
// they were, and a click on it shows it in Sessions (`showFromPanel`). The window passes what
// the panels show and what their clicks do.
//
// Every panel starts with a head (PanelHead.tsx, through SessionPanel.tsx `QueueStrip`): what it
// shows, what's commonly done to that, each with its key, the way back where it's shown in
// another's place, and Next (⌘]),
// which goes on through what waits on you in the view (useViewQueues.ts): Sessions' sessions,
// PRs' reviews, Todo's and Kanban's todos, and once those have run out, the view where the next
// kind waits. On the canvas and in Schedules it stays dimmed: there's no order there.

import { useMemo, useRef, useState, type MutableRefObject, type ReactNode } from 'react';
import { accountLimitFor } from '../accountLimit';
import { renameAhead } from '../ahead';
import { dismissTodoHint, openUrl, peekBeside, peekHide } from '../api';
import { refId, type Entities } from '../canvas/model';
import type { SelectionBatch, SelectionControl } from '../canvas/selection';
import { showContextMenu, type MenuSpec } from '../contextMenu';
import { deviceOf } from '../devices';
import { middleTruncate } from '../format';
import type { LaneItem, Placed } from '../lanes';
import { lineageOf } from '../lineage';
import { repoReviews } from '../repoSettings';
import { errorText, type Report } from '../report';
import { scheduleBySession, waitingRunsFor } from '../schedules';
import type * as menus from '../menus';
import { sessionItemOf, unarchived, type ListRow, type PrSessionsElsewhere } from '../boardLists';
import { onlyNamed } from '../teamPrs';
import type { TodoItem, useTodoStore } from '../todos';
import type { Board, DevicesView, Lane, Pr, PrItem, ScheduleItem, Session, Starting, TerminalGlance, Todo, Usage } from '../types';

/** Nothing yet, the same each render, for a panel's memos. */
const NO_USAGE: Usage[] = [];
const NO_LANES: Lane[] = [];
import type { WaitingQueue } from '../useWaitingQueue';
import type { ListPicksKeys, useListPicks } from '../useListPicks';
import type { useTodoView } from '../useTodoView';
import { Inspector } from './Inspector';
import { PeekOnHover, type PeekSession, type PlaceActs, type ShowSession } from './PanelSession';
import { PrInspector } from './PrInspector';
import type { PanelBackTo } from './primitives';
import type { PrRowItem } from './PrsView';
import type { SessionItem } from './SessionsView';
import { SessionPanel, type SessionPanelProps } from './SessionPanel';
import { BotPanel } from './BotFace';
import { PrBots } from './PrBot';
import { botOf, isStandIn, sessionPanelPrs } from '../bots';
import { openBotDialog } from '../botDialog';
import { StartingPanel, startingMenu } from './StartingPanel';
import type { FindAsk } from './ThreadFind';
import { NamedPr } from './NamedPr';
import { PrPickPanel } from './PrPickPanel';
import { SessionPickPanel } from './SessionPickPanel';
import { WorktreePickPanel } from './WorktreePickPanel';
import { TodoPanel, TodoPickPanel } from './TodoPanel';
import { TodoStrip, type TodoActions } from './TodoStrip';
import { todoBackAhead, todoLeftAhead } from '../ahead';
import { dueItem } from '../menus';
import { todoSnoozeMenu } from '../snooze';
import type { ViewQueues } from '../useViewQueues';

/** A session with no terminals of Codealong's own: one list, so its panel isn't drawn again for
 *  a new empty one with every board. */
const NO_TERMINALS: TerminalGlance[] = [];

/** A panel shown in place of another: `from` is the row whose panel it is, `key` the PR, the
 *  worktree or the pending start (`Starting.at`) it shows. */
export interface Drill {
  from: string;
  key: string;
  kind: 'pr' | 'lane' | 'starting';
}

/** What the canvas or map currently has selected for its panel: one card, one schedule, a homogeneous multi-selection, or null. */
export type CanvasPicked =
  | { kind: 'lane'; lane: Lane }
  | { kind: 'session'; lane: Lane; session: Session }
  | { kind: 'todo'; item: TodoItem }
  | { kind: 'pr'; pr: PrItem }
  | { kind: 'schedule'; schedule: ScheduleItem }
  | { kind: 'sessions'; items: SessionItem[] }
  | { kind: 'todos'; items: TodoItem[] }
  | { kind: 'worktrees'; items: LaneItem[] }
  | { kind: 'prs'; items: PrRowItem[] }
  | null;

export function canvasPicked(
  batch: SelectionBatch,
  entities: Entities,
  todoItems: readonly TodoItem[],
  prRowOf: (pr: PrItem) => PrRowItem,
  schedules: readonly ScheduleItem[] = [],
  archivedByKey?: ReadonlyMap<string, { lane: Lane; session: Session }>,
): CanvasPicked {
  if (!batch) return null;
  if (batch.kind === 'schedule') {
    const schedule = schedules.find((s) => s.id === batch.id);
    return schedule ? { kind: 'schedule', schedule } : null;
  }
  if (batch.kind === 'one') {
    const selected = batch.item;
    switch (selected.ref) {
      case 'worktree': {
        const lane = entities.lanes.get(selected.key);
        return lane ? { kind: 'lane', lane } : null;
      }
      case 'session': {
        const p = entities.sessions.get(selected.key) ?? archivedByKey?.get(selected.key);
        return p ? { kind: 'session', lane: p.lane, session: p.session } : null;
      }
      case 'todo': {
        const item = todoItems.find((r) => r.todo.id === selected.key);
        return item ? { kind: 'todo', item } : null;
      }
      case 'pr': {
        const pr = entities.prs.get(selected.key);
        return pr ? { kind: 'pr', pr } : null;
      }
    }
  }
  switch (batch.kind) {
    case 'sessions': {
      const items = batch.keys.flatMap((k) => { const p = entities.sessions.get(k) ?? archivedByKey?.get(k); return p ? [sessionItemOf(p)] : []; });
      return items.length > 1 ? { kind: 'sessions', items } : items.length === 1 ? { kind: 'session', lane: items[0].lane, session: items[0].session } : null;
    }
    case 'todos': {
      const items = batch.keys.flatMap((k) => { const r = todoItems.find((t) => t.todo.id === k); return r ? [r] : []; });
      return items.length > 1 ? { kind: 'todos', items } : items.length === 1 ? { kind: 'todo', item: items[0] } : null;
    }
    case 'worktrees': {
      const items: LaneItem[] = batch.keys.flatMap((k) => { const lane = entities.lanes.get(k); return lane ? [{ kind: 'lane' as const, key: lane.id, lane }] : []; });
      return items.length > 1 ? { kind: 'worktrees', items } : items.length === 1 ? { kind: 'lane', lane: items[0].lane } : null;
    }
    case 'prs': {
      const items = batch.keys.flatMap((k) => { const pr = entities.prs.get(k); return pr ? [prRowOf(pr)] : []; });
      return items.length > 1 ? { kind: 'prs', items } : items.length === 1 ? { kind: 'pr', pr: items[0].pr } : null;
    }
  }
}

/** Which panel width kind a `CanvasPicked` uses in `panelKindOf`. */
export function canvasPanelKind(picked: CanvasPicked): 'lane' | 'session' | 'todo' | 'pr' | 'schedule' | null {
  if (!picked) return null;
  if (picked.kind === 'sessions') return 'session';
  if (picked.kind === 'todos') return 'todo';
  if (picked.kind === 'worktrees') return 'lane';
  if (picked.kind === 'prs') return 'pr';
  return picked.kind;
}

/** Keyboard pick-batch bridge so session/worktree/PR chords act on multi-selected Map/Canvas cards. */
export function canvasBatchKeys(
  picked: CanvasPicked,
  batch: ReturnType<typeof useListPicks>['batch'],
  ctrl: MutableRefObject<SelectionControl | null>,
): ListPicksKeys | null {
  if (!picked) return null;
  const clear = () => ctrl.current?.clear();
  if (picked.kind === 'sessions') return { count: picked.items.length, step: () => {}, all: () => {}, clear, actions: () => batch.sessionsActions(picked.items) };
  if (picked.kind === 'worktrees') return { count: picked.items.length, step: () => {}, all: () => {}, clear, actions: () => batch.lanesActions(picked.items) };
  if (picked.kind === 'prs') return { count: picked.items.length, step: () => {}, all: () => {}, clear, actions: () => batch.prsActions(picked.items) };
  return null;
}

type TodoView = ReturnType<typeof useTodoView>;

export interface MainPanelProps {
  view: string;
  selected: ListRow | null;
  selectedLane: Lane | null;
  /** The canvas's selected card or multi-selection batch. */
  canvasPicked: CanvasPicked;
  /** Imperative controls to narrow or trim a Map/Canvas selection from PickPanel rows. */
  canvasSelectionControl?: MutableRefObject<SelectionControl | null>;
  board: Board | null;
  now: number;
  loading: boolean;
  laneById: Map<string, Lane>;
  homes: Map<string, Placed>;
  devices: DevicesView | null;
  projectTodos: Todo[];
  todoStore: Pick<ReturnType<typeof useTodoStore>, 'todos' | 'labels' | 'run'>;
  todoLinks: { bySession: Map<string, Todo[]>; byLane: Map<string, Todo[]> };
  prRowOf: (pr: PrItem) => PrRowItem;
  /** The sessions other machines say worked on each PR (useBoardLists.ts `prSessions`). */
  prSessions: PrSessionsElsewhere;
  pickedRows: TodoItem[];
  todo: Pick<TodoView, 'startForTodo' | 'startForTodos' | 'todoMenu' | 'todoLinkMenu' | 'todoMoreMenu' | 'labelMenu' | 'projectsForTodos' | 'duePick' | 'duePicked' | 'selectTodoRow' | 'pickMenu' | 'todoEdit' | 'pickDueHere'>;
  /** Rows picked together in Sessions (sessions, or worktrees' headings) and in PRs
   *  (useListPicks.ts): their panel shows in place of one row's. */
  picks: ReturnType<typeof useListPicks>;
  /** What a panel shows in its place, and from which: the session a PR's or todo's panel shows,
   *  the PR (`pr`) a session's, worktree's or todo's does, or the worktree (`lane`) any of them does. */
  drill: Drill | null;
  setDrill: (drill: Drill | null) => void;
  /** Sessions' way through what waits on you, which its panel works through. */
  queue: WaitingQueue<boolean>;
  /** Each view's way through what waits on you, which the strip's Next goes by. */
  views: ViewQueues;
  /** The row whose panel's box takes the cursor. */
  boxFocus: string | null;
  panelMax: boolean;
  togglePanelMax: () => void;
  /** A PR's panel in PRs takes the whole window. */
  prPanelMax: boolean;
  togglePrPanelMax: () => void;
  actionsRef: { readonly current: { session: (lane: Lane, s: Session, pin: 'session' | 'worktree') => menus.SessionActions } };
  open: (lane: Lane | null, targetId: string | null | undefined) => void;
  newSession: (at: { laneId: string | null }) => void;
  /** A start the quick panel left for its first prompt (NewSession.tsx), which Sessions shows in
   *  place of the selected row's panel. */
  newSessionPanel: ReactNode;
  showLaneFromPanel: (lane: Lane) => void;
  showSessionFromPanel: (lane: Lane, session: Session) => void;
  /** Shows a schedule in the Schedules view, from a session it ran. */
  showSchedule: (id: string) => void;
  /** The Schedules view's panel, which the window draws (SchedulePanel.tsx), its sessions doing
   *  what a PR's or a todo's do here (`places`). */
  schedulePanel: (places: PlaceActs) => ReactNode;
  /** Renders a schedule's panel right inside the Board page when a schedule is selected on Map. */
  boardSchedulePanel: (item: ScheduleItem, places: PlaceActs) => ReactNode;
  /** Shows a schedule inside the Board page instead of leaving the Board view. */
  onShowBoardSchedule?: (id: string) => void;
  /** A session picked in its schedule's panel there, whose own panel shows in its place, with the
   *  way back to the schedule's. */
  scheduleSession: (Placed & { back: { label: string; onBack: () => void } }) | null;
  /** What the Schedules view's panel shows (App.tsx `panelFrom`) and what its way back says: what
   *  a worktree's heading over the list shows in its place belongs to it (`drill`). */
  scheduleFrom: { key: string; label: string } | null;
  showTodoFromPanel: (todo: Todo) => void;
  laneMenu: (lane: Lane) => void;
  sessionMenu: (lane: Lane, s: Session, pin: 'session' | 'worktree') => void;
  sessionMenuSpec: (lane: Lane, s: Session, pin: 'session' | 'worktree') => MenuSpec;
  lanePrMenu: (lane: Lane) => void;
  /** A click on a PR's chip: the PR in PRs, or on GitHub when the board doesn't list it. */
  showPr: (pr: Pr) => void;
  /** A PR's right-click menu, as its row in PRs has it: at the pointer, or `at` (below a button). */
  prMenu: (r: PrRowItem, at?: { x: number; y: number }) => void;
  prChipMenu: (lane: Lane, pr: Pr) => void;
  reviewMenuFrom: (pr: Pick<PrItem, 'number' | 'url' | 'repoSlug' | 'lanes'> & Partial<Pick<PrItem, 'key' | 'mine'>>, el: Element) => void;
  reviewedPr: (lane: Lane, pr: Pr) => Pick<PrItem, 'number' | 'title' | 'url' | 'repoSlug' | 'lanes'>;
  setPreviewFor: (laneId: string) => void;
  setToast: (message: string | null) => void;
  /** The window's way of saying how things went, with its progress for what takes a moment. */
  report: Report;
  /** What the conversation's find bar opens on in a session's panel, by the session's key: the
   *  words a search found it by in what was said, wherever the panel shows it (Sessions, the
   *  canvas, in a PR's or todo's place). */
  findIn: (sessionKey: string) => FindAsk | null;
}

export function MainPanel(props: MainPanelProps) {
  const { view, selected, selectedLane, canvasPicked, canvasSelectionControl, board, now, loading, laneById, homes, devices, projectTodos, todoStore, todoLinks, prRowOf, prSessions, pickedRows, picks, drill, setDrill, queue, views, boxFocus, panelMax, togglePanelMax, prPanelMax, togglePrPanelMax, actionsRef, open, newSession, newSessionPanel, showLaneFromPanel, showSessionFromPanel, showSchedule, schedulePanel, boardSchedulePanel, onShowBoardSchedule, scheduleSession, scheduleFrom, showTodoFromPanel, laneMenu, sessionMenu, sessionMenuSpec, lanePrMenu, showPr, prMenu, prChipMenu, reviewMenuFrom, reviewedPr, setPreviewFor, setToast, report, findIn } = props;
  const { startForTodo, startForTodos, todoMenu, todoLinkMenu, todoMoreMenu, labelMenu, projectsForTodos, duePick, duePicked, selectTodoRow, pickMenu, todoEdit, pickDueHere } = props.todo;
  // What the strip's Next goes by in this view, or why it goes nowhere.
  const viewQueue = views.strip(view);
  const nowhere = views.nowhere;
  const runTodo = todoStore.run;
  const { run: runQueue } = queue;
  // Whether the panel shows a session's strip now, set as it renders: Sessions' panel can show a
  // PR it drilled to or what's picked instead, while the queue still has the session selected.
  const stripShown = useRef(false);
  stripShown.current = false;
  // The schedule each session came from, for the line over its title.
  const bySchedule = useMemo(() => scheduleBySession(board?.schedules), [board?.schedules]);

  /** A session a PR's or todo's panel lists, in the peek beside the panel while the pointer rests
   *  on it, level with what it rests on (`at`: its row, its chip, a review's Session link), and on
   *  the words a search found it by. The PR or todo stays where it was; a click in the peek gives
   *  it the keyboard, and its Main window button shows the session in Sessions, as a click on it
   *  in the panel does (`showFromPanel`). */
  const peekFromPanel: PeekSession = (lane, session, at) => {
    // The peek has your own sessions: a teammate's shows with a click.
    if (lane.teammate) return;
    const row = at.getBoundingClientRect();
    const panel = (at.closest('.ca-insp') ?? at).getBoundingClientRect();
    peekBeside(session.key, { x: panel.left, y: row.top, w: panel.width, h: row.height }, findIn(session.key)?.words).catch((e: unknown) => setToast(errorText(e)));
  };
  // What a click on one of them does. The peek up for it goes first: the pointer is still where
  // it was, which would keep it up over the window the session goes to. One that didn't hide
  // goes once the pointer leaves it.
  const showFromPanel: ShowSession = (lane, session) => {
    peekHide().catch(() => {});
    // Listed in a worktree it only worked in, it shows where it lives, which is its row's.
    const at = (session.visitor && homes.get(session.key)) || { lane, session };
    showSessionFromPanel(at.lane, at.session);
  };
  const openFromPanel = (lane: Lane, session: Session) => {
    peekHide().catch(() => {});
    open(lane, session.openTarget);
  };
  // What a schedule's panel's worktrees and sessions do, and a worktree's sessions, as the ones in
  // a PR's or a todo's do, with the peek on a hover.
  const panelPlaces: PlaceActs = { onShowSession: showFromPanel, onOpenSession: openFromPanel, onShowLane: showLaneFromPanel, onLaneMenu: laneMenu, onSessionMenu: (lane, s) => sessionMenu(lane, s, 'worktree') };
  const peeking = (panel: ReactNode) => <PeekOnHover.Provider value={peekFromPanel}>{panel}</PeekOnHover.Provider>;

  /** What the strip over a todo's panel runs: Start (⌘N), Done (⇧⌘E), Snooze (⌃⌘1–7) and Due….
   *  Done or snoozed, one that waits goes on to the next, as a session does in Sessions; one that
   *  doesn't stays. Snoozing again or waking one that's snoozed, which doesn't wait, does neither. */
  const todoActions = (item: TodoItem): TodoActions => {
    const t = item.todo;
    const left = (done: menus.Left) => void views.todos.left(t.id, done);
    const done = () => {
      todoEdit.run({ op: 'update', id: t.id, patch: { status: 'done' } });
      left('done');
    };
    const asleep = (t.snoozedUntil ?? 0) > now;
    const snooze = todoSnoozeMenu(t, now, (act) => {
      if (asleep) {
        // Nothing made a moment before keeps a woken one out: the board says whether it waits.
        todoBackAhead([t.id]);
        act.catch((e: unknown) => setToast(errorText(e)));
        return;
      }
      todoLeftAhead([t.id], act.then(() => null)).catch((e: unknown) => setToast(errorText(e)));
      left('snoozed');
    }, true);
    // Pick a date… opens the picker of the panel the strip is over, wherever that is.
    return { start: () => startForTodo(item), done: t.status === 'done' ? undefined : done, snooze, due: dueItem([t], { ...todoEdit, pickDate: pickDueHere }) };
  };
  const todoPanel = (item: TodoItem) => drilledPanel(item.key, middleTruncate(item.todo.title, 40)) ?? todoOwnPanel(item);
  const todoOwnPanel = (item: TodoItem) => {
    const acts = todoActions(item);
    // ⌘N starts a session for the todo selected in the list: the strip says it where that's this one.
    const listed = view === 'todo' || view === 'kanban';
    return (
    <PeekOnHover.Provider value={peekFromPanel}>
      <TodoPanel
        key={item.todo.id}
        strip={(head) => <TodoStrip todo={item.todo} lane={item.lane} actions={acts} queue={viewQueue} hotkeys={{ nowhere }} head={head} panel startKey={listed} />}
        item={item}
        todos={todoStore.todos}
        onShowTodo={showTodoFromPanel}
        labels={todoStore.labels}
        lanes={laneById}
        now={now}
        // Done from its status, or from Jev's Mark done, is the strip's Done, which goes on.
        onRun={(op) => (acts.done && op.op === 'update' && op.id === item.todo.id && op.patch.status === 'done' && Object.keys(op.patch).length === 1 ? acts.done() : runTodo(op))}
        onStart={() => startForTodo(item)}
        onShowSession={showFromPanel}
        onOpenSession={openFromPanel}
        onShowLane={showLaneFromPanel}
        onLaneMenu={(lane) => laneMenu(lane)}
        onSessionMenu={(lane, s) => sessionMenu(lane, s, 'worktree')}
        onLinkMenu={(at) => todoLinkMenu(item, at)}
        onMoreMenu={(at) => todoMoreMenu(item, at, acts.snooze)}
        onMenu={() => todoMenu(item)}
        onLabelMenu={labelMenu}
        onError={setToast}
        hint={board?.decisions?.todos ? board.todoHints?.[item.todo.id] : null}
        onDismissHint={() => void dismissTodoHint(item.todo.id)}
        suggest={!!board?.decisions?.todos}
        projects={projectsForTodos}
        pickDue={duePick === item.todo.id}
        onPickDue={duePicked}
      />
    </PeekOnHover.Provider>
    );
  };
  /** Several todos picked together: one session for all of them. */
  const todoPickPanel = (rows: TodoItem[]) => (
    <TodoPickPanel
      items={rows}
      todos={todoStore.todos}
      onStart={() => startForTodos(rows)}
      onShow={(r) => selectTodoRow(r, 'one')}
      onLeaveOut={(r) => selectTodoRow(r, 'toggle')}
      onMoreMenu={(at) => pickMenu(rows, at)}
    />
  );
  /** A PR's panel; in PRs, or in place of a session's in Sessions, it can take the whole window
   *  (`max`: whether it does, and the way to switch). */
  const prPanel = (item: PrRowItem, max?: { on: boolean; toggle: () => void }, back?: PanelBackTo): ReactNode =>
    // One only a team's talk names is read from GitHub, and is a PR like any other then.
    onlyNamed(item.pr) ? <NamedPr key={item.pr.key} item={item} whole={(pr) => wholePrPanel(prRowOf(pr), max, back, true)} /> : wholePrPanel(item, max, back);
  const wholePrPanel = (item: PrRowItem, max?: { on: boolean; toggle: () => void }, back?: PanelBackTo, unlisted = false): ReactNode =>
    drilledPanel(item.key, `PR #${item.pr.number}`) ?? (
    <PeekOnHover.Provider value={peekFromPanel}>
      <PrBots.Provider value={board?.prBots}>
        <PrInspector
          key={item.pr.key}
          item={item}
          unlisted={unlisted}
          now={now}
          report={report}
          lanes={board?.lanes ?? []}
          usage={board?.usage ?? []}
          reviews={repoReviews(board, item.pr.repoSlug)}
          apps={board?.apps}
          bots={board?.bots}
          teamFiles={board?.teamFiles}
          onMenu={(at) => prMenu(item, at)}
          onShowSession={showFromPanel}
          onOpenSession={openFromPanel}
          onShowLane={showLaneFromPanel}
          onLaneMenu={laneMenu}
          onSessionMenu={(lane, s) => sessionMenu(lane, s, 'worktree')}
          maximized={max?.on}
          onMaximize={max?.toggle}
          back={back}
          queue={viewQueue}
          nowhere={nowhere}
        />
      </PrBots.Provider>
    </PeekOnHover.Provider>
  );
  const inspector = (lane: Lane | null, back?: PanelBackTo) => peeking(
    <Inspector
      back={back}
      queue={viewQueue}
      nowhere={nowhere}
      // The window's keys for a worktree are the selected row's: this one's in Sessions, shown
      // for its own row.
      keys={view === 'sessions' && !back && !!lane && lane.id === selectedLane?.id}
      lane={lane}
      apps={board?.apps ?? { terminal: 'Terminal', terminalId: '', editor: 'Editor', editorId: '' }}
      now={now}
      onOpen={(id) => open(lane, id)}
      onNewSession={() => lane && newSession({ laneId: lane.id })}
      todos={lane ? todoLinks.byLane.get(lane.id) : undefined}
      onShowTodo={showTodoFromPanel}
      places={panelPlaces}
      onMenu={lane ? () => laneMenu(lane) : undefined}
      onPrMenu={() => lane && lanePrMenu(lane)}
      onShowPr={() => lane?.pr && showPr(lane.pr)}
      onReviewPr={lane?.pr ? (el) => lane.pr && reviewMenuFrom(reviewedPr(lane, lane.pr), el) : undefined}
      onSetPreview={lane && !lane.device ? () => setPreviewFor(lane.id) : undefined}
    />
  );

  /** A session's own panel: its last prompt and response, how to open it, its details. Given its
   *  row in Sessions, it works through what waits on you from there. */
  const sessionPanel = (lane: Lane, session: Session, back?: { label: string; onBack: () => void }, row?: string) => {
    // In Sessions it works through what waits on you: what's left after it, and how the last went.
    const queued = row !== undefined;
    if (queued) stripShown.current = true;
    const drillFrom = row ?? (view === 'schedules' ? scheduleFrom?.key : view === 'kanban' ? selected?.key : undefined);
    const sessionDevice = deviceOf(devices, isStandIn(session) ? lane.id : session.key);
    const accountLimit = accountLimitFor(
      session,
      lane.device ? (devices?.lanes ?? []) : (board?.lanes ?? []),
      lane.device ? (sessionDevice?.usage ?? []) : (board?.usage ?? []),
      now,
      lane.device?.short ?? null,
    );
    const sessionBot = botOf(board?.bots, session);
    return (
      <NamedSessionPanel
        schedules={board?.schedules}
        key={session.key}
        usage={board?.usage ?? NO_USAGE}
        lanes={board?.lanes ?? NO_LANES}
        lane={lane}
        session={session}
        bot={sessionBot}
        waiting={waitingRunsFor(board?.schedules, board?.bots, session.key)}
        accountLimit={accountLimit}
        terminals={board?.terminals?.[session.key] ?? NO_TERMINALS}
        apps={board?.apps ?? { terminal: 'Terminal', terminalId: '', editor: 'Editor', editorId: '' }}
        now={now}
        onOpen={(id) => open(lane, id)}
        onShowLane={showLaneFromPanel}
        prs={sessionPanelPrs(board?.prs ?? [], board?.lanes ?? NO_LANES, lane, session, sessionBot, prSessions)}
        onShowPr={showPr}
        onOpenPr={(p) => openUrl(p.url).catch((e: unknown) => setToast(String(e)))}
        onPrMenu={(p) => prChipMenu(lane, p)}
        todos={todoLinks.bySession.get(session.key)}
        onShowTodo={showTodoFromPanel}
        lineage={lineageOf(session, homes, board)}
        schedule={bySchedule.get(session.key) ?? null}
        onShowSchedule={view === 'canvas' && onShowBoardSchedule ? onShowBoardSchedule : showSchedule}
        onShowSession={showSessionFromPanel}
        onSessionMenu={(l, x) => sessionMenu(l, x, 'session')}
        onShowStarting={drillFrom ? (st) => setDrill({ from: drillFrom, key: String(st.at), kind: 'starting' }) : undefined}
        onStartingMenu={(st) => void showContextMenu(startingMenu(st, () => { if (drill?.kind === 'starting' && drill.key === String(st.at)) setDrill(null); }, setToast)).catch((err: unknown) => setToast(String(err)))}
        onMenu={(at) => void showContextMenu(sessionMenuSpec(lane, session, 'session'), at).catch((err: unknown) => setToast(String(err)))}
        onThreadMenu={(items) => void showContextMenu(items).catch((err: unknown) => setToast(String(err)))}
        find={findIn(session.key)}
        // The keyboard stays where it was: the next one's box doesn't take the cursor.
        // Elsewhere the strip's Seen is the session's own action, which sets one aside while its
        // side conversation answers, as its menu does.
        onSeen={queued ? () => void runQueue('seen', false) : undefined}
        device={sessionDevice}
        back={back}
        onFailed={(why) => {
          // Not dealt with after all: it comes round again. Its box has gone, as the panel went on
          // to the next, so the strip over that one says why, as the waiting window's does; a
          // toast where no strip shows now (another view, a PR drilled to, several picked).
          queue.again(session.key);
          const said = `Didn’t send to ${session.title}, so it’s back in its box: ${why}`;
          if (!stripShown.current || !queue.say({ text: said, error: true })) setToast(said);
        }}
        // In Sessions it goes through the sessions that wait on you; elsewhere through what the
        // view does (Kanban's todos), or nowhere.
        queue={viewQueue}
        notice={queued ? queue.notice : null}
        // The strip is always there, with what's commonly done to a session and the keys for it,
        // which are the row selected's, or the session's selected under its schedule; on the canvas
        // they're none of them. Back and forward are in the title bar.
        hotkeys={{ nowhere, noKeys: !((selected?.kind === 'agent' && selected.session.key === session.key) || (view === 'schedules' && scheduleSession?.session.key === session.key)), ownQueue: queued }}
        // Everywhere, for what its header's boxes offer (Carry on, a move to another account) and
        // its account's menu in the box; the strip that also reads them is Sessions' alone.
        actions={actionsRef.current.session(lane, session, 'session')}
        onRenameFailed={setToast}
        report={report}
        onDone={queued ? (done) => void queue.answered(session.key, done) : undefined}
        autoFocus={row !== undefined && boxFocus === row}
        maximized={row !== undefined && panelMax}
        onMaximize={row !== undefined ? togglePanelMax : undefined}
      />
    );
  };
  /** What the panel of `from` was asked to show in its place, with the way back: the PR a
   *  session's, worktree's or todo's chip shows, or the worktree a chip or link shows. */
  const drilledPanel = (from: string | undefined, label: string): ReactNode => {
    if (!drill || drill.from !== from) return null;
    const back = { label, onBack: () => setDrill(null) };
    if (drill.kind === 'starting') {
      let found: { parentKey: string; starting: Starting } | null = null;
      for (const [parentKey, list] of Object.entries(board?.starting ?? {})) {
        const hit = list.find((s) => String(s.at) === drill.key);
        if (hit) {
          found = { parentKey, starting: hit };
          break;
        }
      }
      if (!found) return null;
      const parent = homes.get(found.parentKey) ?? (selected?.kind === 'agent' && selected.session.key === found.parentKey ? { lane: selected.lane, session: selected.session } : undefined);
      if (!parent) return null;
      const startLane = laneById.get(found.starting.lane);
      return (
        <StartingPanel
          key={found.starting.at}
          starting={found.starting}
          parent={parent}
          now={now}
          variant="panel"
          queue={viewQueue}
          hotkeys={{ nowhere }}
          back={back}
          onDone={() => setDrill(null)}
          onShowLane={startLane ? () => showLaneFromPanel(startLane) : undefined}
          canOpenTerminal={!!startLane}
        />
      );
    }
    if (drill.kind === 'lane') {
      // Schedules' headings name this Mac's worktrees whichever machine the sidebar shows: one it
      // leaves out is the board's, with its archived sessions left out as everywhere else.
      const lane = laneById.get(drill.key) ?? unarchived((board?.lanes ?? []).filter((l) => l.id === drill.key))[0];
      return lane ? inspector(lane, back) : null;
    }
    const pr = board?.prs.find((p) => p.key === drill.key);
    // In Sessions it takes the session's panel's place in the whole window too, and gives the
    // list back as that panel would.
    const max = view === 'sessions' ? { on: panelMax, toggle: togglePanelMax } : undefined;
    return pr ? prPanel(prRowOf(pr), max, back) : null;
  };

  /** The canvas/map's selected card or multi-selection batch as its view's panel shows it. */
  const canvasPanel = (() => {
    switch (canvasPicked?.kind) {
      case 'lane':
        return inspector(canvasPicked.lane);
      case 'session':
        return sessionPanel(canvasPicked.lane, canvasPicked.session);
      case 'todo':
        return todoPanel(canvasPicked.item);
      case 'pr':
        return prPanel(prRowOf(canvasPicked.pr));
      case 'schedule':
        return peeking(boardSchedulePanel(canvasPicked.schedule, panelPlaces));
      case 'sessions':
        return (
          <SessionPickPanel
            items={canvasPicked.items}
            actions={picks.batch.sessionsActions(canvasPicked.items)}
            onShow={(r) => canvasSelectionControl?.current?.selectOnly(refId('session', r.session.key))}
            onLeaveOut={(r) => canvasSelectionControl?.current?.deselect(refId('session', r.session.key))}
            onMoreMenu={(at) => picks.batch.sessionsMenu(canvasPicked.items, at)}
          />
        );
      case 'todos':
        return (
          <TodoPickPanel
            items={canvasPicked.items}
            todos={todoStore.todos}
            onStart={() => startForTodos(canvasPicked.items)}
            onShow={(r) => canvasSelectionControl?.current?.selectOnly(refId('todo', r.todo.id))}
            onLeaveOut={(r) => canvasSelectionControl?.current?.deselect(refId('todo', r.todo.id))}
            onMoreMenu={(at) => pickMenu(canvasPicked.items, at)}
          />
        );
      case 'worktrees':
        return (
          <WorktreePickPanel
            items={canvasPicked.items}
            actions={picks.batch.lanesActions(canvasPicked.items)}
            onShow={(r) => canvasSelectionControl?.current?.selectOnly(refId('worktree', r.lane.id))}
            onLeaveOut={(r) => canvasSelectionControl?.current?.deselect(refId('worktree', r.lane.id))}
            onMoreMenu={(at) => picks.batch.lanesMenu(canvasPicked.items, at)}
          />
        );
      case 'prs':
        return (
          <PrPickPanel
            items={canvasPicked.items}
            actions={picks.batch.prsActions(canvasPicked.items)}
            onShow={(r) => canvasSelectionControl?.current?.selectOnly(refId('pr', r.pr.key))}
            onLeaveOut={(r) => canvasSelectionControl?.current?.deselect(refId('pr', r.pr.key))}
            onMoreMenu={(at) => picks.batch.prsMenu(canvasPicked.items, at)}
          />
        );
      default:
        return null;
    }
  })();

  return view === 'schedules' ? (
    ((scheduleFrom ? drilledPanel(scheduleFrom.key, middleTruncate(scheduleFrom.label, 40)) : null) ?? (scheduleSession ? sessionPanel(scheduleSession.lane, scheduleSession.session, scheduleSession.back) : peeking(schedulePanel(panelPlaces))))
  ) : view === 'canvas' ? (
    canvasPanel ?? (
      <aside className="ca-insp ca-insp--empty">
        <p>Select a card to see its conversation, schedule, todo or PR.</p>
      </aside>
    )
  ) : view === 'todo' ? (
    pickedRows.length > 0 ? (
      todoPickPanel(pickedRows)
    ) : selected?.kind === 'todo' ? (
      todoPanel(selected)
    ) : (
      <aside className="ca-insp ca-insp--empty">
        <p>{projectTodos.length || loading ? 'Select a todo to see its description, labels and the sessions on it.' : 'Todos are work you mean to hand an agent. Add one on the left.'}</p>
      </aside>
    )
  ) : view === 'kanban' ? (
    // A card's own panel: picked todos, picked sessions, a todo's, or a session's with its conversation.
    pickedRows.length > 0 ? (
      todoPickPanel(pickedRows)
    ) : picks.sessions.rows.length > 0 ? (
      <SessionPickPanel
        items={picks.sessions.rows}
        actions={picks.sessions.actions()}
        onShow={(r) => picks.sessions.select(r, 'one')}
        onLeaveOut={(r) => picks.sessions.select(r, 'toggle')}
        onMoreMenu={picks.sessions.menu}
      />
    ) : selected?.kind === 'todo' ? (
      todoPanel(selected)
    ) : selected?.kind === 'agent' ? (
      (drilledPanel(selected.key, middleTruncate(selected.session.title, 40)) ?? sessionPanel(selected.lane, selected.session))
    ) : (
      <aside className="ca-insp ca-insp--empty">
        <p>{loading ? 'Reading todos…' : 'Select a card to see its todo, or a session with its conversation.'}</p>
      </aside>
    )
  ) : view === 'prs' ? (
    picks.prs.rows.length > 0 ? (
      <PrPickPanel items={picks.prs.rows} actions={picks.prs.actions()} onShow={(r) => picks.prs.select(r, 'one')} onLeaveOut={(r) => picks.prs.select(r, 'toggle')} onMoreMenu={picks.prs.menu} />
    ) : selected?.kind === 'pr' ? (
      prPanel(selected, { on: prPanelMax, toggle: togglePrPanelMax })
    ) : (
      <aside className="ca-insp ca-insp--empty">
        <p>Select a PR to see its description, reviews and changes.</p>
      </aside>
    )
  ) : view === 'sessions' && newSessionPanel ? (
    newSessionPanel
  ) : view === 'sessions' && picks.sessions.rows.length > 0 ? (
    <SessionPickPanel
      items={picks.sessions.rows}
      actions={picks.sessions.actions()}
      onShow={(r) => picks.sessions.select(r, 'one')}
      onLeaveOut={(r) => picks.sessions.select(r, 'toggle')}
      onMoreMenu={picks.sessions.menu}
    />
  ) : view === 'sessions' && picks.worktrees.rows.length > 0 ? (
    <WorktreePickPanel
      items={picks.worktrees.rows}
      actions={picks.worktrees.actions()}
      onShow={(r) => picks.worktrees.select(r, 'one')}
      onLeaveOut={(r) => picks.worktrees.select(r, 'toggle')}
      onMoreMenu={picks.worktrees.menu}
    />
  ) : view === 'sessions' && selected?.kind === 'agent' ? (
    (drilledPanel(selected.key, middleTruncate(selected.session.title, 40)) ?? sessionPanel(selected.lane, selected.session, undefined, selected.key))
  ) : (
    (drilledPanel(selected?.key, selectedLane?.callsign ?? 'the worktree') ?? inspector(selectedLane))
  );
}

/** A session's panel in the main window, whose name a double-click makes a field in its header,
 *  as Rename does in the windows that show a session as a card. Rename in its menu and ⌃⌘R still
 *  open the sheet (RenameDialog.tsx), which serves rows whose session the panel isn't showing too.
 *  Whether its name is a field is the panel's own, keyed by its session: one that went with its
 *  name still a field (⌘E went on to the next) heard no blur, and isn't a field when it's back. */
function NamedSessionPanel({ onRenameFailed, report, usage, lanes, schedules, ...panel }: SessionPanelProps & { schedules?: ScheduleItem[]; onRenameFailed: (why: string) => void; report: Report; usage: Usage[]; lanes: Lane[] }) {
  const [naming, setNaming] = useState(false);
  const { session, actions, bot } = panel;
  // A bot with no session (bots.ts `standIn`) has its own panel, which writes to it.
  if (isStandIn(session) || (session.archived && session.bot?.current && bot?.archivedAt != null)) return bot ? <BotPanel schedules={schedules} device={panel.device} bot={bot} session={session} lane={panel.lane} now={panel.now} usage={usage} lanes={lanes} report={report} queue={panel.queue} hotkeys={panel.hotkeys} autoFocus={panel.autoFocus} onMenu={panel.onMenu} onEdit={() => openBotDialog(bot)} prs={panel.prs} onShowPr={panel.onShowPr} onOpenPr={panel.onOpenPr} onPrMenu={panel.onPrMenu} /> : null;
  return (
    <SessionPanel
      {...panel}
      report={report}
      actions={actions?.rename ? { ...actions, rename: { ...actions.rename, run: () => setNaming(true) } } : actions}
      renaming={naming}
      onRename={(name) => {
        setNaming(false);
        if (name) renameAhead(session, name).catch((e: unknown) => onRenameFailed(errorText(e)));
      }}
    />
  );
}
