// What the main window has selected, and what its panel shows for it (App.tsx): the row selected
// among the rows a view lists, the session whose conversation the panel shows, and which panel
// is on the right. Pure functions of what the window has, with tests (mainSelection.test.ts), and
// the hook (`useSelectedRow`) that keeps a bot selected when another of its sessions takes over.

import { useEffect, useRef, useState, type Dispatch, type SetStateAction } from 'react';
import type { ListRow } from './boardLists';
import { BOT_PREFIX, isStandIn } from './bots';
import type { RefKind } from './canvas/model';
import { moveDraft } from './drafts';
import type { LaneItem } from './lanes';
import type { View } from './mainViews';
import type { TodoItem } from './todos';
import { dialogUp } from './ui/focusTrap';
import type { Drill } from './ui/MainPanel';
import type { PrRowItem } from './ui/PrsView';
import type { SessionItem } from './ui/SessionsView';
import { useNamedPr } from './useNamedPr';

/** The bot id a row stands for as the bot itself: its live current session or its stand-in,
 *  never an earlier archived session (`bot.current === false`) opened on purpose. */
export function selectedBotId(row: ListRow | null | undefined): string | null {
  if (row?.kind !== 'agent') return null;
  const bot = row.session.bot;
  if (!bot) return null;
  return bot.current || isStandIn(row.session) ? bot.id : null;
}

/** What a selection falls back on when the view's list no longer has its row. */
export interface SelectionHas {
  /** Every todo and every PR the project has, listed now or not. */
  todoItems: readonly TodoItem[];
  prRows: readonly PrRowItem[];
  /** The session shown in Sessions as you moved it, while it's the one selected. */
  held: SessionItem | undefined;
  /** Every listed active session in Sessions, including those in folded sections: folding the
   *  section holding the selected session keeps it in the panel until another row is picked. */
  activeSessions?: readonly SessionItem[];
  /** When the selected row in Sessions was a bot's own row (its live current session or stand-in),
   *  that bot's id, so selection stays on the bot when a new session takes over or drops briefly
   *  to a stand-in while the replacement starts, rather than jumping to another session in its
   *  worktree or its archived earlier session. Omitted when an earlier archived session was picked. */
  followedBotId?: string | null;
  /** The selected archived session hydrated on demand when Archived is open, even if it sits past
   *  the currently loaded pages of `visible` (useArchivedSessions.ts). */
  archivedSelected?: SessionItem;
  /** In Sessions, the worktree selected by its id, whether the list has its heading or not. */
  chosenLane: LaneItem | undefined;
  /** When landing on a non-session Kanban history stop with nothing saved yet, prefer a non-agent
   *  row over falling back to an agent card. */
  preferNonAgent?: boolean;
}

/** Keeps a row matching `selectedKey` only while it still stands for `botId` when following a bot,
 *  so a rotated session that moved into Done & Archived yields to the bot's new session instead. */
function keepsBot(row: ListRow | undefined, botId: string | null): ListRow | undefined {
  return row && (!botId || selectedBotId(row) === botId) ? row : undefined;
}

/** The bot's current row (its live session or stand-in) among `visible` or `activeSessions`. */
function botRowFor(botId: string | null, visible: readonly ListRow[], activeSessions?: readonly SessionItem[]): ListRow | undefined {
  if (!botId) return undefined;
  return visible.find((r) => selectedBotId(r) === botId) ?? activeSessions?.find((r) => selectedBotId(r) === botId);
}

/**
 * The row selected, among `visible`, the rows the view lists: the one whose key is `selectedKey`,
 * and when the list doesn't have it, what the selection holds on. A todo that leaves the list
 * (marked done while Done is folded, or no longer matching the search or a filter) stays in the
 * panel, and so does a PR that leaves it (one you merge moves under Merged & closed, folded). A
 * session listed under another worktree now (its commands moved there) stays selected; a bot's own
 * row follows the bot when a new session takes over or briefly drops to a stand-in; when another
 * selected agent's line goes (you marked it seen, it stopped), the selection stays on its worktree
 * rather than jumping to the top; and a session you're moving stays in Sessions' panel as it was
 * until its copy takes its place. With nothing to hold on, the top session, else the top row.
 */
export function selectedRow(view: View, selectedKey: string | null, visible: readonly ListRow[], has: SelectionHas): ListRow | null {
  // Dashboards lists no rows, Queue has a selection of its own (WaitingWork.tsx), and the canvas has a selection of its own (its cards'): what was
  // selected in another view, or kept from the last launch, stays out of the window's keys there,
  // which would otherwise act on a session that isn't shown.
  if (view === 'team' || view === 'dashboards' || view === 'queue' || view === 'canvas') return null;
  const [selectedLaneId, selectedSessionKey] = selectedKey?.split('::') ?? [];
  const botId =
    view === 'sessions'
      ? (has.followedBotId ?? (selectedSessionKey?.startsWith(BOT_PREFIX) ? selectedSessionKey.slice(BOT_PREFIX.length) : null))
      : null;
  const direct = keepsBot(visible.find((r) => r.key === selectedKey), botId);
  return (
    direct ??
    (view === 'todo' || (view === 'kanban' && selectedKey?.startsWith('todo:'))
      ? has.todoItems.find((r) => r.key === selectedKey)
      : view === 'prs'
        ? has.prRows.find((r) => r.key === selectedKey)
        : (keepsBot(visible.find((r) => r.kind === 'agent' && r.session.key === selectedSessionKey), botId) ??
          keepsBot(has.activeSessions?.find((r) => r.key === selectedKey || r.session.key === selectedSessionKey), botId) ??
          has.held ??
          botRowFor(botId, visible, has.activeSessions) ??
          has.archivedSelected ??
          has.chosenLane ??
          visible.find((r) => r.kind !== 'pr' && r.kind !== 'todo' && r.lane.id === selectedLaneId))) ??
    (has.preferNonAgent ? visible.find((r) => r.kind !== 'agent') : undefined) ??
    visible.find((r) => r.kind === 'agent') ??
    visible[0] ??
    null
  );
}

/** Whether `el` is a session's or bot's ordinary reply textarea in the main panel (never the New
 *  session panel's prompt box or a `/side` question box). */
function isReplyComposer(el: EventTarget | null): el is HTMLTextAreaElement {
  return el instanceof HTMLTextAreaElement && !!el.closest('.ca-sessinsp:not(.ca-newsess) .ca-composer:not(.is-aside)');
}

/** Tracks the main panel's focused reply textarea element, surviving DOM removal when a bot's panel
 *  remounts across a session takeover so focus returns to the new box (re-checking `isReplyComposer`
 *  at handoff time so toggling `/side` without a new `focusin` never transfers focus to the live bot). */
function usePanelComposerFocus(): { readonly current: HTMLTextAreaElement | null } {
  const focused = useRef<HTMLTextAreaElement | null>(null);
  useEffect(() => {
    const onFocusIn = (e: FocusEvent) => {
      focused.current = isReplyComposer(e.target) ? e.target : null;
    };
    const onFocusOut = (e: FocusEvent) => {
      if (e.target !== focused.current) return;
      if (e.relatedTarget !== null || (e.target instanceof Node && e.target.isConnected)) {
        focused.current = isReplyComposer(e.relatedTarget) ? e.relatedTarget : null;
      }
    };
    document.addEventListener('focusin', onFocusIn, true);
    document.addEventListener('focusout', onFocusOut, true);
    return () => {
      document.removeEventListener('focusin', onFocusIn, true);
      document.removeEventListener('focusout', onFocusOut, true);
    };
  }, []);
  return focused;
}

export interface UseSelectedRowInput {
  view: View;
  loading: boolean;
  selectedKey: string | null;
  setSelectedKey: Dispatch<SetStateAction<string | null>>;
  visible: readonly ListRow[];
  has: Omit<SelectionHas, 'followedBotId'>;
  showArchived: boolean;
  drill: Drill | null;
  setDrill: Dispatch<SetStateAction<Drill | null>>;
  setBoxFocus: Dispatch<SetStateAction<string | null>>;
  /** Keep an open New session panel over the row that automatically takes the old one's place,
   *  even when the last session leaves and there's no row left. */
  onFollowKey?: { readonly current: (fromKey: string, toKey: string | null) => void };
}

/** Keep the first row shown on opening the list, and the replacement shown when a session
 *  leaves it for Done & Archived. A bot between sessions keeps its own selection instead. */
function useListSelection(input: UseSelectedRowInput, followedBotId: string | null) {
  const { view, selectedKey, setSelectedKey, visible, has, showArchived, onFollowKey } = input;
  const [, selectedSessionKey] = selectedKey?.split('::') ?? [];
  // Done hides the row before the archive confirms it. Remember that it was picked while
  // active so an archived session opened on purpose (or restored on launch) still shows.
  const activePick = useRef<string | null>(null);
  const departed = !showArchived && has.archivedSelected && activePick.current === selectedKey && !followedBotId;
  // A search can list the Done row even with the archive closed. Leave it out of this one
  // selection, just like the copy fetched by key, so neither takes the replacement's place.
  const rows = departed ? visible.filter((r) => r.kind !== 'agent' || !r.session.archived || r.session.key !== selectedSessionKey) : visible;
  const row = selectedRow(view, selectedKey, rows, { ...has, followedBotId, archivedSelected: departed ? undefined : has.archivedSelected });
  const key = row?.key ?? null;
  const sameSession = row?.kind === 'agent' && row.session.key === selectedSessionKey;
  const archived = sameSession && row.session.archived;
  useEffect(() => {
    if (view !== 'sessions' || activePick.current !== selectedKey) activePick.current = null;
    if (view === 'sessions' && sameSession) activePick.current = archived ? null : selectedKey;
    // A click in the meantime takes precedence over either default.
    if ((selectedKey === null && key !== null) || (departed && !sameSession)) {
      if (selectedKey !== null) onFollowKey?.current(selectedKey, key);
      setSelectedKey((k) => (k === selectedKey ? key : k));
    }
  }, [view, selectedKey, sameSession, archived, departed, key, setSelectedKey, onFollowKey]);
  return { selected: row, selectedSessionKey, sameSession };
}

/** Resolves the selected row for the main window, pins the initial top row once the board loads,
 *  and keeps selection (plus any drilled panel, unsent draft, and composer focus) on a bot when
 *  another of its sessions takes over or briefly drops to its stand-in. A PR shown by name
 *  (`showNamedPr`, useNamedPr.ts) can be the one selected with no row of its own. */
export function useSelectedRow(input: UseSelectedRowInput): { selected: ListRow | null; botFollowed: boolean; shownDrill: Drill | null; showNamedPr: ReturnType<typeof useNamedPr>['show'] } {
  const { view, loading, selectedKey, setSelectedKey, has, drill, setDrill, setBoxFocus, onFollowKey } = input;
  const { among, show: showNamedPr } = useNamedPr();
  const [followedBot, setFollowedBot] = useState<{ key: string; botId: string } | null>(null);
  const composerFocused = usePanelComposerFocus();
  const followedBotId = view === 'sessions' && selectedKey !== null && followedBot?.key === selectedKey ? followedBot.botId : null;
  const { selected, selectedSessionKey, sameSession } = useListSelection({ ...input, has: { ...has, prRows: among(has.prRows) } }, followedBotId);
  const botIdNow = view === 'sessions' ? selectedBotId(selected) : null;
  const selectedRowKey = selected?.key ?? null;
  const botFollowed =
    view === 'sessions' &&
    !loading &&
    selectedKey !== null &&
    selectedRowKey !== null &&
    selectedRowKey !== selectedKey &&
    botIdNow !== null &&
    (botIdNow === followedBotId || selectedSessionKey === `${BOT_PREFIX}${botIdNow}`);
  // Re-key a drilled panel in the same render as the bot handoff so it never unmounts for one
  // commit while the effect updates `drill` state.
  const shownDrill = botFollowed && drill && drill.from === selectedKey && selectedRowKey !== null ? { ...drill, from: selectedRowKey } : drill;

  useEffect(() => {
    if (loading || view !== 'sessions') return;
    if (botFollowed && selectedKey !== null && selectedRowKey !== null && botIdNow !== null) {
      const fromKey = selectedKey;
      const toKey = selectedRowKey;
      const fromSession = fromKey.split('::')[1] ?? '';
      const toSession = toKey.split('::')[1] ?? '';
      moveDraft(fromSession, toSession);
      onFollowKey?.current(fromKey, toKey);
      setSelectedKey((k) => (k === fromKey ? toKey : k));
      setFollowedBot({ key: toKey, botId: botIdNow });
      setDrill((d) => (d && d.from === fromKey ? { ...d, from: toKey } : d));
      if (isReplyComposer(composerFocused.current) && !dialogUp() && !document.querySelector('.ca-newsess')) {
        setBoxFocus(toKey);
      }
      return;
    }
    const nextKey = selectedKey ?? selectedRowKey;
    if (botIdNow !== null && selectedRowKey !== null && (selectedRowKey === nextKey || sameSession)) {
      const trackKey = nextKey ?? selectedRowKey;
      setFollowedBot((prev) => (prev?.key === trackKey && prev.botId === botIdNow ? prev : { key: trackKey, botId: botIdNow }));
    } else if (followedBot?.key !== selectedKey) {
      // Keep the bot association while `selectedKey` is unchanged and the bot temporarily has no
      // row in this view (e.g. a watched orchestrator bot during its rotation gap).
      setFollowedBot((prev) => (prev === null ? prev : null));
    }
  }, [loading, view, botFollowed, selectedKey, selectedRowKey, botIdNow, sameSession, followedBot?.key, setSelectedKey, setDrill, setBoxFocus, composerFocused, onFollowKey]);

  return { selected, botFollowed, shownDrill, showNamedPr };
}

/** What says which session the panel shows. */
export interface ShownSessionOn {
  /** The session picked in a schedule's panel, which shows in its place, by key. */
  scheduleSession: string | null;
  /** A PR or a worktree shows in the panel's place (`Drill`). */
  drilled: boolean;
  selected: ListRow | null;
  /** The one card selected on the canvas. */
  canvasSel: { ref: RefKind; key: string } | null;
}

/** The session whose conversation the panel shows, by key: in Sessions, from a schedule's, on a
 *  Kanban card, or as the canvas's selected card; never a bot's stand-in, which is no session
 *  (bots.ts `standIn`). One a PR's or todo's panel shows in the peek
 *  isn't it: the panel stays on the PR or todo. */
export function shownSessionOf(view: View, on: ShownSessionOn): string | null {
  return view === 'schedules'
    ? on.scheduleSession
    : view === 'sessions' || (view === 'kanban' && !on.drilled)
      ? on.selected?.kind === 'agent' && !on.selected.session.key.startsWith(BOT_PREFIX)
        ? on.selected.session.key
        : null
      : view === 'canvas' && on.canvasSel?.ref === 'session'
        ? on.canvasSel.key
        : null;
}

/** The panels the window shows on the right, each with a width of its own. */
export type PanelKind = 'pr' | 'todo' | 'session' | 'schedule' | 'lane';

/** What says which panel is on the right. */
export interface PanelOn {
  /** The Board view with no board to show: nothing can be selected, so it has no panel. */
  boardless: boolean;
  /** Whether the user explicitly hid the right-hand inspector panel on Board views. */
  boardPanelHidden?: boolean;
  /** A session picked in a schedule's panel shows in its place. */
  scheduleSession: boolean;
  /** What the canvas's selected card is; none when nothing is selected there. */
  canvasKind: 'lane' | 'session' | 'todo' | 'pr' | 'schedule' | null;
  /** The kind of the row selected. */
  selectedKind: ListRow['kind'] | undefined;
}

/** Which panel is on the right, for its width: the view's own, or on the canvas/map the selected
 *  card's (staying open at session width when nothing is selected unless explicitly hidden). */
export function panelKindOf(view: View, on: PanelOn): PanelKind | null {
  // Dashboards draws its own panel, of an item picked (ui/dashboards/DashboardsHost.tsx).
  return on.boardless || view === 'team' || view === 'dashboards' || ((view === 'canvas' || view === 'kanban') && on.boardPanelHidden)
    ? null
    : view === 'schedules'
      ? on.scheduleSession
        ? 'session'
        : 'schedule'
      : view === 'queue'
        ? 'session'
        : view === 'canvas'
        ? (on.canvasKind ?? 'session')
        : view === 'prs'
          ? 'pr'
          : view === 'todo' || (view === 'kanban' && on.selectedKind !== 'agent')
            ? 'todo'
            : (view === 'sessions' || view === 'kanban') && on.selectedKind === 'agent'
              ? 'session'
              : 'lane';
}

/** Whether the right panel takes the whole window (⇧⌘F): only a session's panel in Sessions or a
 *  PR's panel in PRs, never a Board view's panel. */
export function panelMaxed(
  view: View,
  panelKind: PanelKind | null,
  on: { panelMax: boolean; prPanelMax: boolean; pickedSessions: number; pickedPrs: number; selectedKind: ListRow['kind'] | undefined },
): boolean {
  return (
    (view === 'sessions' && panelKind === 'session' && on.panelMax && on.pickedSessions === 0) ||
    (view === 'prs' && on.selectedKind === 'pr' && on.prPanelMax && on.pickedPrs === 0)
  );
}
