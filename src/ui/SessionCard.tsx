// A session as a card of its own, wherever a window shows one session with a box to answer it:
// the floating bar's peek and a session kept on the desktop (Peek.tsx), and the waiting window
// (Waiting.tsx). It's the session's panel (SessionPanel.tsx) with what's the same in all
// of them done once: what the header says around the session (its PRs, its todos, the sessions it
// came from and that came of it), the session's menu on ⋯ and on a right-click, the menus of the
// PRs and sessions the header names, and the Sessions list's shortcuts for the session shown:
// ⌘E marks it seen, ⌃⌘A archives it, ⌃⌘R renames it, ⌃⌘P pins it in Sessions and ⌃` opens a
// terminal in its folder, each shown beside its item in the menu. Its terminals of Codealong's own
// show in the drawer under its box, as in the main window's panel, so what Run on a command in its
// conversation prints shows in the card you ran it from. It draws at the zoom, ⌘= ⌘- ⌘0
// zoom it as they do the board's windows (zoom.ts, cardHost.ts `zoomKey`), and ⌘R reloads what it
// shows (cardHost.ts `reloadKey`).
//
// A window says only what differs: how it reports, how it opens things and shows them in
// Codealong (a click on a PR's chip shows the PR's card in the session's place in the notch and
// the waiting window, PrCard.tsx, and the PR in the main window from the peek), what it does once
// the session has left (the peek goes away, the waiting window goes on to the next), and what it
// adds (a queue, a pin that keeps it on the desktop). The card holds Merge and done…'s dialog
// (MergeDone.tsx) for every one of them, for its menus and its header.

import { useEffect, useMemo, useState } from 'react';
import { accountLimitFor } from '../accountLimit';
import { openUrl, setPinned, showMain } from '../api';
import { showContextMenu, type MenuAction, type MenuSpec } from '../contextMenu';
import { useEditorIcons } from '../editors';
import * as menus from '../menus';
import { chordPressed } from '../platform';
import { errorText, type Report } from '../report';
import { useLatest } from '../latest';
import { sessionContext } from '../sessionContext';
import { useStartAccounts } from '../startAccounts';
import { besideOf, ownTerminalFor } from '../terminals';
import { useSideAnswering } from '../side';
import type { Board, Lane, Pr, PrItem, Session, TerminalGlance, Todo } from '../types';
import type { PrSessionsElsewhere } from '../boardLists';
import { reloadKey, zoomKey } from './cardHost';
import { dialogUp } from './focusTrap';
import { useMergeDone } from './MergeDone';
import { useDoneHelpers } from './DoneHelpers';
import { runFolder } from './RunButton';
import { SessionPanel, type SessionPanelProps } from './SessionPanel';
import { StartingPanel, startingMenu } from './StartingPanel';
import { waitingRunsFor } from '../schedules';
import { botOf } from '../bots';

/** What the card reads from the board: what's around the session, and what's pinned in Sessions. */
export type CardBoard = Pick<Board, 'prs' | 'lanes' | 'todos' | 'sides' | 'starting' | 'nudgeAbout' | 'reviews' | 'repos' | 'teamFiles' | 'terminals'> & {
  pinned?: string[];
  labels?: Board['labels'];
  usage?: Board['usage'];
  /** For what waits for the session's turn to end (schedules.ts `waitingRunsFor`). */
  schedules?: Board['schedules'];
  bots?: Board['bots'];
  archivedCounts?: Board['archivedCounts'];
  archivedRev?: Board['archivedRev'];
};

const NO_TERMINALS: TerminalGlance[] = [];

/** What a window does for a session's actions (menus.ts `SessionCan`), less what the card knows
 *  for every window: the apps, what's on the desktop, the pin and the shortcuts. A window that has
 *  the board gives its worktrees, for Move to worktree. */
export type WindowCan = Pick<menus.SessionCan, 'report' | 'open' | 'reveal' | 'reply' | 'rename' | 'left' | 'failed' | 'moving' | 'worktrees'>;

interface SessionCardProps extends Pick<SessionPanelProps, 'zoom' | 'queue' | 'notice' | 'find' | 'hotkeys' | 'autoFocus' | 'autoAdvance' | 'reconnecting' | 'keys' | 'renaming' | 'onRename' | 'onKeep' | 'keepTitle' | 'onClose' | 'closeTitle' | 'onSending' | 'onSent' | 'onFailed' | 'onAnswered' | 'onDone' | 'onLoaded' | 'device'> {
  lane: Lane;
  session: Session;
  /** The terminal's name and the editors installed, for the ways to open it. */
  apps: Board['apps'];
  now: number;
  /** The board as the window has it; without one yet, the header says only what the session's
   *  own worktree does. */
  board: CardBoard | null | undefined;
  /** Other devices' worktrees when the card shows a remote session without them in `board.lanes`. */
  there?: readonly Lane[];
  /** The sessions your other Macs say worked on each PR, for a remote session's (`LiveSession.prsElsewhere`). */
  prsElsewhere?: PrSessionsElsewhere;
  /** What this window does for the session shown. */
  can: WindowCan;
  /** And for another session the header names: one it came from, or that came of it. */
  canFor: (lane: Lane, session: Session) => WindowCan;
  /** The session shown is on its way out: the window asked for another, which hasn't come yet
   *  (the notch keeps the old card up meanwhile, never an empty one). Its shortcuts do nothing
   *  until then, so a quick ⌃⌘W or ⌘E doesn't act on the session you just left. */
  outgoing?: boolean;
  /** A click on one of those. */
  onShowSession: (lane: Lane, session: Session) => void;
  onShowLane: (lane: Lane) => void;
  onShowTodo: (todo: Todo) => void;
  /** Shows a PR the board lists in the main window: Open in main window, in its menu, and a click
   *  on its chip without `onFollowPr`. */
  onShowPr?: (pr: PrItem) => void;
  /** A click on the chip of a PR the board lists: shows its card in this window, in the session's
   *  place (PrCard.tsx `from`). */
  onFollowPr?: (pr: PrItem) => void;
  /** More of the menu of a PR the board lists, where the window has more (its session). */
  prCan?: (pr: PrItem) => Partial<menus.PrCan>;
}

/** Pin session or Unpin session, as Sessions has it: pinned sessions lead that list. */
function pinItem(board: CardBoard | null | undefined, s: Session, report: Report): MenuAction | undefined {
  const pinned = board?.pinned;
  if (!pinned) return undefined;
  const on = pinned.includes(s.key);
  const save = () =>
    setPinned(on ? pinned.filter((k) => k !== s.key) : [s.key, ...pinned]).then(
      () => report.info(on ? 'Unpinned in Sessions.' : 'Pinned at the top of Sessions.'),
      (e: unknown) => report.error(errorText(e)),
    );
  return { label: on ? 'Unpin session' : 'Pin session', run: () => void save() };
}

/** Listens for a session card's keyboard chords (`menus.CHORDS`), zoom and reload. Pressing ⇧⌘E
 *  on an already-archived session still moves the queue on (or puts a peek away), as Mark as done
 *  does. */
function useCardKeys({
  enabled,
  actions,
  leaving,
  archived,
  left,
  report,
}: {
  enabled: boolean;
  actions: menus.SessionActions;
  leaving: boolean;
  archived: boolean;
  left: WindowCan['left'];
  report: Report;
}) {
  const now = useLatest({ actions, leaving, archived, left, report });
  useEffect(() => {
    if (!enabled) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.isComposing) return;
      const cur = now.current;
      if (zoomKey(e, cur.report) || reloadKey(e, cur.report) || dialogUp()) return;
      const run =
        menus.chorded(cur.actions, e)?.run ??
        (cur.archived && cur.left && chordPressed(menus.CHORDS.done ?? '', e) ? () => cur.left?.('archived already') : null);
      if (!run) return;
      e.preventDefault();
      // Taken, so nothing else acts on it, but not run: it would be for the session going.
      if (cur.leaving) return;
      run();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [enabled, now]);
}

export function SessionCard({ lane, session, apps, now, board, there, prsElsewhere, can, canFor, outgoing = false, onShowSession, onShowLane, onShowTodo, onShowPr, onFollowPr, prCan, renaming, ...panel }: SessionCardProps) {
  const { report } = can;
  const icons = useEditorIcons(apps);
  const onDesktop = menus.useDesktopPins();
  // Merge and done…'s dialog, back after a refusal only on its own session's card: the card may
  // have gone on, or been put away, by then, so the window says why too (menus.ts
  // `SessionCan.mergeDone`).
  const mergingDone = useMergeDone(false, session.key);
  // Mark as done's question about helpers whose work isn't over (menus.ts `doneHelpers`).
  const askingHelpers = useDoneHelpers();
  // Whether its side conversation answers, for ⌘E on one that needs you (menus.ts `answering`).
  const answering = useSideAnswering(session.key);
  /** A window's part for a session, with the card's: the same menu in every window. */
  const whole = (s: Session, base: WindowCan): menus.SessionCan => ({
    ...base,
    ...({
      terminal: apps.terminal,
      editors: { apps, icons },
      desktop: onDesktop,
      pin: pinItem(board, s, report),
      mergeDone: board ? { prs: board.prs, ask: mergingDone.ask } : undefined,
      doneHelpers: board ? { lanes: board.lanes, there, ask: askingHelpers.ask } : undefined,
      labels: board?.labels,
      // Its terminal under its box, for the session shown; another the header names opens its
      // folder in your terminal app, as it has no drawer here. The terminal it runs in isn't in a
      // card's drawer (SessionPanel.tsx), so with only that one, ⌃` opens a shell beside it.
      answering: s.key === session.key && answering,
      ownTerminal: s.key === session.key ? ownTerminalFor(s.key, runFolder(lane, s), apps.runIn, besideOf(board?.terminals?.[s.key] ?? NO_TERMINALS), (e: unknown) => report.error(errorText(e)), panel.device) : undefined,
      keys: 'chords',
    } satisfies menus.CanIn<'card'>),
  });
  const mine = whole(session, can);
  // Where one that isn't running goes on (Resume in, Carry on) is its account's places, which a
  // window reads once: the card shows them as they come in.
  useStartAccounts(!session.live);
  const actions = menus.sessionActions(lane, session, mine);
  const context = useMemo(() => sessionContext(board, lane, session, prsElsewhere), [board, lane, session, prsElsewhere]);
  const accountLimit = useMemo(
    () =>
      accountLimitFor(
        session,
        lane.device ? (there ?? board?.lanes ?? []) : (board?.lanes ?? []),
        lane.device ? (panel.device?.usage ?? []) : (board?.usage ?? []),
        now,
        lane.device?.short ?? null,
      ),
    [session, lane.device, there, board?.lanes, board?.usage, panel.device?.usage, now],
  );
  const [shownStartingAt, setShownStartingAt] = useState<number | null>(null);
  const shownStarting = shownStartingAt != null ? (context.lineage.starting.find((s) => s.at === shownStartingAt) ?? null) : null;
  const show = (spec: MenuSpec, at?: { x: number; y: number }) => void showContextMenu(spec, at).catch((e: unknown) => report.error(errorText(e)));

  // The Sessions list's shortcuts, for the session shown, and ⌘= ⌘- ⌘0, which zoom it as they do
  // the board's windows. Not while its name is being typed or a pending helper is open in its place.
  useCardKeys({
    enabled: !renaming && !shownStarting,
    actions,
    leaving: outgoing || !!panel.reconnecting,
    archived: !!session.archived && !lane.teammate,
    left: can.left,
    report,
  });

  const open = (url: string) => void openUrl(url).catch((e: unknown) => report.error(errorText(e)));
  /** A PR's menu, as every window has it: for one the board lists, with showing it in Codealong
   *  and pinning it to the desktop. */
  const prMenu = (pr: Pr) => {
    const item = board?.prs.find((p) => p.url === pr.url);
    show(menus.prMenu(item ?? pr, { report, reveal: item && onShowPr ? () => onShowPr(item) : undefined, desktop: onDesktop, ...(item ? prCan?.(item) : undefined) }));
  };
  /** A click on a PR's chip: the PR here or in the main window, or on GitHub when the board
   *  doesn't list it. */
  const follow = onFollowPr ?? onShowPr;
  const showPr = (pr: Pr) => {
    const item = board?.prs.find((p) => p.url === pr.url);
    if (item && follow) follow(item);
    else open(pr.url);
  };

  if (shownStarting) {
    const startLane = board?.lanes.find((l) => l.id === shownStarting.lane);
    return (
      <StartingPanel
        key={shownStarting.at}
        variant="card"
        starting={shownStarting}
        parent={{ lane, session }}
        now={now}
        zoom={panel.zoom}
        queue={panel.queue}
        notice={panel.notice}
        hotkeys={panel.hotkeys}
        back={{ label: session.title, onBack: () => setShownStartingAt(null) }}
        onDone={() => setShownStartingAt(null)}
        onShowLane={startLane ? () => onShowLane(startLane) : undefined}
        canOpenTerminal={!!startLane}
        onClose={panel.onClose}
        closeTitle={panel.closeTitle}
      />
    );
  }

  // A reconnecting bot still takes answers by bot id. Keep message copying available too,
  // but leave out every action that would go to the session it has left.
  const controls: Pick<SessionPanelProps, 'actions' | 'onOpen' | 'onMenu' | 'onThreadMenu'> = panel.reconnecting
    ? { onOpen: () => {}, onThreadMenu: (items) => show(items) }
    : {
        actions,
        onOpen: (target) => can.open(lane, target),
        onMenu: (at) => show(menus.sessionMenu(lane, session, mine), at),
        onThreadMenu: (items) => show([...items, 'separator', ...menus.sessionMenu(lane, session, mine, 'message')]),
      };

  return (
    <SessionPanel
      key={session.key}
      variant="card"
      lane={lane}
      session={session}
      apps={apps}
      now={now}
      {...panel}
      renaming={renaming}
      {...controls}
      accountLimit={accountLimit}
      onShowLane={onShowLane}
      prs={context.prs}
      onShowPr={follow && showPr}
      onOpenPr={(pr) => open(pr.url)}
      onPrMenu={prMenu}
      todos={context.todos}
      onShowTodo={onShowTodo}
      lineage={context.lineage}
      schedule={context.schedule}
      waiting={waitingRunsFor(board?.schedules, board?.bots, session.key)}
      bot={botOf(board?.bots, session)}
      report={report}
      onShowSchedule={(id) => void showMain({ kind: 'schedule', id })}
      onShowSession={onShowSession}
      onSessionMenu={(l, s) => show(menus.sessionMenu(l, s, whole(s, canFor(l, s))))}
      onShowStarting={(st) => setShownStartingAt(st.at)}
      onStartingMenu={(st) => show(startingMenu(st, () => setShownStartingAt((at) => (at === st.at ? null : at)), (why) => report.error(why)))}
      terminals={board?.terminals?.[session.key] ?? NO_TERMINALS}
      dialog={
        <>
          {mergingDone.dialog}
          {askingHelpers.dialog}
        </>
      }
    />
  );
}
