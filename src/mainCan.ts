// What the main window can do to a session and to a worktree (menus.ts `SessionCan`, `LaneCan`),
// for their right-click menus and for its keys, which run the same actions. App.tsx says what the
// window has on each render (`MainHas`), and a session's or a worktree's is made from that as
// its menu opens or a key asks: with what only this window does (rename it in a sheet, add it to
// a todo, pin it, add it to a board, undo an archive, follow a session it moves to its copy).

import type { Dispatch, SetStateAction } from 'react';
import { sessionItemOf, type HelperCount, type ListRow, type RunCount, type SideCount } from './boardLists';
import { openBotArchive, openBotAttach, openBotDelete, openBotDialog, openBotOf } from './botDialog';
import { openSessionDelete } from './sessionDelete';
import type { RefKind } from './canvas/model';
import type { MenuAction, MenuSpec } from './contextMenu';
import { deviceOf } from './devices';
import { forkOriginKeys } from './handoff';
import { isFinished } from './lanes';
import type { View } from './mainViews';
import * as menus from './menus';
import type { Pins } from './pins';
import { errorText, type Report } from './report';
import { relatedMenuItems } from './rowSignal';
import { ownTerminalFor } from './terminals';
import type { Board, DevicesView, Label, Lane, Session } from './types';
import { revealSessionKey } from './ui/BotConversation';
import { runFolder } from './ui/RunButton';
import type { SessionItem } from './ui/SessionsView';
import type { SettingsSection } from './ui/SettingsDialog';
import type { Archived } from './ui/Toasts';
import type { ComposerContext } from './ui/TodoView';

/** A session being followed in Sessions while a move or fork creates its copy. */
export interface MovingSession {
  from: SessionItem;
  /** A fork can come from an unselected row. Wait only while this selection stays put. */
  fork?: { over: string | undefined; view: View };
  /** Exact key when returned, `'origin'` when matched asynchronously by `origin.key`, or `null`
   *  while the move request is still in flight. */
  to: string | 'origin' | null;
  /** Pre-existing forks of `from` snapshotted before the move started. */
  known: ReadonlySet<string>;
}

/** What the window has, as one render has it. */
export interface MainHas {
  report: Report;
  view: View;
  /** Opens one of a worktree's targets where it lives. */
  open: (lane: Lane, target: string) => void;
  board: Board | null;
  /** Your other devices: a session on one that shows its terminals here opens one there. */
  devices: DevicesView | null;
  editors: menus.Editors | undefined;
  newSession: (at: { laneId: string | null }) => void;
  /** Add to todo and Remove from todo (useTodoView.ts `todoMenuItems`), as the latest render has them. */
  todoItems: { readonly current: (project: string, link: { worktree?: string; session?: string }, context: ComposerContext, title?: string) => MenuSpec };
  sessionPins: Pins;
  lanePins: Pins;
  toggleLanePin: (lane: Lane) => void;
  /** What's pinned to the desktop, and the sessions kept in windows of their own. */
  onDesktop: ReadonlySet<string>;
  keptSessions: ReadonlySet<string>;
  /** The sheet that renames a session, by its key. */
  setRenaming: (key: string) => void;
  /** It left what waits on you: on to the next from the one shown in Sessions. */
  leftAndOn: (s: Session, done: menus.Left) => void;
  /** Archives sessions or takes them out of the archive, with the toast's Undo; and the Undo alone. */
  setArchived: (keys: string[], archived: boolean, title: string) => void;
  setArchivedUndo: (undo: Archived | null) => void;
  /** Sessions' queue, for one whose merge was refused to come round again. */
  queue: { again: (key: string) => void };
  /** Merge and done…'s dialog, and Mark as done's question about helpers. */
  mergingDone: { ask: (ask: menus.MergeDoneAsk) => boolean };
  doneHelpers: menus.DoneHelpersCan | undefined;
  /** The row selected, and the session shown in Sessions as you moved it. */
  selected: ListRow | null;
  setMoving: Dispatch<SetStateAction<MovingSession | null>>;
  /** Add to board › for one thing. */
  boardItems: (ref: RefKind, keys: string[]) => MenuSpec;
  /** Counts and toggle state for finished helpers, headless runs and side conversations in Sessions. */
  helpersOf?: (sessionKey: string) => HelperCount | undefined;
  runsOf?: (sessionKey: string) => RunCount | undefined;
  sidesOf?: (sessionKey: string) => SideCount | undefined;
  helpersShown?: ReadonlySet<string>;
  toggleHelpers?: (shownKey: string) => void;
  /** Offers `Select N finished` on a finished session's menu in Sessions when two or more are listed. */
  selectFinished?: (lane: Lane, s: Session) => MenuAction | undefined;
  todoStore: { labels: Label[] };
  /** The worktree whose preview URL is being set, Settings at a section, Clean up worktree… and
   *  Delete worktree…. */
  setPreviewFor: (id: string) => void;
  openSettings: (section?: SettingsSection, focus?: string | null) => void;
  setCleaning: (lanes: Lane[]) => void;
  setDeleting: (lane: Lane) => void;
}

/**
 * What this window can do to a session, for its menu and its keys. Each list pins what it shows:
 * Sessions pins the session; the board and the sidebar, lists of worktrees, pin the session's
 * worktree.
 */
export function sessionCanOf(has: MainHas, lane: Lane, s: Session, pin: 'session' | 'worktree'): menus.SessionCan {
  const { report, view, board, sessionPins, lanePins, selected } = has;
  return {
    report,
    keys: view === 'sessions' ? 'chords' : true,
    open: has.open,
    terminal: board?.apps.terminal ?? 'Terminal',
    editors: has.editors,
    newSession: () => has.newSession({ laneId: lane.id }),
    ownTerminal: ownTerminalFor(s.key, runFolder(lane, s), board?.apps.runIn, board?.terminals?.[s.key], (e: unknown) => report.error(errorText(e)), deviceOf(has.devices, s.key)),
    todos: has.todoItems.current(lane.project, { session: s.key }, { session: s.key, worktree: lane.id, label: `${s.account} in ${lane.callsign}` }, s.title),
    pin:
      pin === 'session'
        ? { label: sessionPins.set.has(s.key) ? 'Unpin session' : 'Pin session', run: () => sessionPins.toggle(s.key) }
        : { label: lanePins.set.has(lane.id) ? 'Unpin worktree' : 'Pin worktree', run: () => has.toggleLanePin(lane) },
    desktop: has.onDesktop,
    windows: has.keptSessions,
    rename: () => has.setRenaming(s.key),
    archiveBot: (id) => {
      const bot = board?.bots?.find((b) => b.id === id);
      if (bot) openBotArchive(bot);
    },
    editBot: (id) => {
      const bot = board?.bots?.find((b) => b.id === id);
      if (bot) openBotDialog(bot);
    },
    deleteSession: openSessionDelete,
    deleteBot: (id) => {
      const bot = board?.bots?.find((b) => b.id === id);
      if (bot) openBotDelete(bot);
    },
    makeBot: () => openBotOf(s, lane),
    attachBot: board?.bots?.length ? { bots: board.bots.filter((b) => b.archivedAt == null && !b.id.startsWith('@')), run: (botId) => openBotAttach({ botId, session: s, lane }) } : undefined,
    botSessions: (id) => {
      const bot = board?.bots?.find((b) => b.id === id);
      return bot && { past: bot.past, show: (key) => revealSessionKey(key, bot.worktree) };
    },
    worktrees: board?.lanes,
    archive: (archived) => {
      if (archived) has.leftAndOn(s, 'archived');
      has.setArchived([s.key], archived, s.title);
    },
    // Undo takes it out of the archive; a terminal it closed stays closed, and it resumes as any other.
    undoDone: (message) => has.setArchivedUndo({ keys: [s.key], title: s.title, message }),
    left: (done) => has.leftAndOn(s, done),
    // Its merge refused: round again in Sessions' queue, with a toast where the dialog didn't
    // come back (another was up).
    failed: (why) => {
      has.queue.again(s.key);
      if (why) report.error(why);
    },
    mergeDone: board ? { prs: board.prs, ask: has.mergingDone.ask } : undefined,
    doneHelpers: has.doneHelpers,
    // Moved from its panel in Sessions, it stays there until its copy takes its place, rather
    // than the panel going on to the next that waits.
    moving: (copy, reason) => {
      const shown = view === 'sessions' && selected?.kind === 'agent' && selected.session.key === s.key;
      if (!shown && !reason) return;
      const wait: MovingSession = {
        from: shown ? selected : sessionItemOf({ lane, session: s }),
        known: forkOriginKeys(board?.lanes ?? [], s.key),
        to: null,
        ...(reason && { fork: { over: selected?.key, view } }),
      };
      has.setMoving(wait);
      void copy.then((to) =>
        has.setMoving((m) => (m !== wait ? m : to ? { ...wait, to: to.kind === 'key' ? to.key : 'origin' } : null)),
      );
    },
    boards: has.boardItems('session', [s.key]),
    related:
      view === 'sessions' && has.toggleHelpers && has.helpersShown
        ? relatedMenuItems(
            s.key,
            { helpers: has.helpersOf?.(s.key), runs: has.runsOf?.(s.key), sides: has.sidesOf?.(s.key) },
            has.helpersShown,
            has.toggleHelpers,
            !!s.bot?.current,
          )
        : [],
    selectFinished: view === 'sessions' && pin === 'session' ? has.selectFinished?.(lane, s) : undefined,
    labels: has.todoStore.labels,
  } satisfies menus.CanIn<'main'>;
}

/** Offers `Select N finished` on a finished session's menu in Sessions once two or more finished
 *  sessions are listed, picking them all together in the list's order. */
export function selectFinishedAction(rows: readonly ListRow[], lane: Lane, s: Session, onPick: (keys: string[]) => void): MenuAction | undefined {
  const finished = rows.filter((r): r is SessionItem => r.kind === 'agent' && !r.session.archived && !r.session.visitor && isFinished(r.session));
  if (finished.length < 2 || !finished.some((r) => r.lane.id === lane.id && r.session.key === s.key)) return undefined;
  return { label: `Select ${finished.length} finished`, run: () => onPick(finished.map((r) => r.key)) };
}

/** What this window can do to a worktree, for its menu and its keys. */
export function laneCanOf(has: MainHas, lane: Lane): menus.LaneCan {
  const { lanePins } = has;
  return {
    report: has.report,
    keys: has.view === 'sessions' ? 'chords' : true,
    open: has.open,
    editors: has.editors,
    newSession: () => has.newSession({ laneId: lane.id }),
    setPreview: () => has.setPreviewFor(lane.id),
    automation: (repo) => has.openSettings('automation', repo),
    todos: has.todoItems.current(lane.project, { worktree: lane.id }, { worktree: lane.id, label: lane.callsign }),
    pin: { label: lanePins.set.has(lane.id) ? 'Unpin worktree' : 'Pin worktree', run: () => has.toggleLanePin(lane) },
    desktop: has.onDesktop,
    boards: has.boardItems('worktree', [lane.id]),
    cleanUp: has.setCleaning,
    deleteWorktree: has.setDeleting,
  };
}
