// What's the same around a session's card in the windows that aren't the board's: the floating
// bar's peek and a session kept on the desktop (Peek.tsx), and the session the bar docked in the
// notch shows under its pills (NotchSession.tsx). Each shows one session as a card
// (SessionCard.tsx) and is told only which, so both go by these: the session as the board has it
// now, while the card is up (`useLiveSession`), or as your other devices say for one of theirs (the
// bar lists those too, barfeed.rs), and what a click on something around it does,
// which is show it in the main window and put the card away (`useCardHost`). A PR waiting on
// your review shown as a card (PrCard.tsx, in the notch) is kept up the same way (`useLivePr`).
// A card in a window that floats draws at the zoom and takes its keys (`zoomKey`, zoom.ts), and
// ⌘R, which reloads what it shows (`reloadKey`, reload.ts).

import { useCallback, useMemo, useRef, useState, useEffect } from 'react';
import type { PrTab } from '../agentReview';
import { barNote, getBoard, prAt, showMain, showsBoard, windowToast, zoomWindows } from '../api';
import { boardView, lanesAhead, observe, useAhead } from '../ahead';
import { showContextMenu } from '../contextMenu';
import { deviceOf, shortOf, withBots } from '../devices';
import { useEditorIcons } from '../editors';
import { followBoard, type Following } from '../followBoard';
import { homeOf } from '../lanes';
import * as menus from '../menus';
import { openWhere, where } from '../open';
import { prRefOf } from '../prLinks';
import { errorText, type Report } from '../report';
import { reloadPressed, reloadWindow } from '../reload';
import { reuse } from '../reuse';
import type { Board, DeviceView, Lane, PrItem, ProjectSummary, Session, Theme, Todo, ToolDisplay, Usage } from '../types';
import { prSessionsOf, type PrSessionsElsewhere } from '../boardLists';
import { useTypingTrace } from '../typingTrace';
import { useDevices, useObserve } from '../useDevices';
import { zoomStep } from '../zoom';
import { usePrLinks } from './PrLink';
import type { CardBoard } from './SessionCard';

/** A session with its worktree, as the window was told of it when it was asked to show it. */
export interface Told {
  lane: Lane;
  session: Session;
}

export interface LiveSession {
  /** The session and its worktree as the board has them now, with what any window changed that
   *  the engine hasn't shown yet (ahead.ts); as told, until a board comes. */
  lane: Lane | null;
  session: Session | null;
  /** The theme, once a board has said. */
  theme: Theme | null;
  /** The zoom, in percent, once a board has said. */
  zoom: number | null;
  /** Whether keyboard shortcuts show all the time, as the board last said (keysShown.ts). */
  showKeys: boolean;
  /** How tool calls appear in conversations, as the board last said (toolDisplay.ts). */
  tools: ToolDisplay;
  /** The board's PRs, worktrees and todos, for what the header says around the session and for
   *  PR links in the conversation, and its terminals of Codealong's own, for the drawer under its
   *  box. The last ones stay for the next session shown. Its bots have your other devices' with
   *  them while the session shown is on one of those. */
  board: CardBoard | null;
  /** The device it's on, when that's another of yours, as your devices last said: whether it's
   *  connected and takes prompts from here (SessionPanel.tsx). */
  device: DeviceView | null;
  /** Asks for the board now: a PR link's card goes by it, and would ask GitHub without. */
  needBoard: () => void;
  /** Your other devices' worktrees, while the session shown is on one of them, as they last
   *  said: a link in its conversation to another session there finds it (SessionLink.tsx). None
   *  for a session of this Mac's, whose card doesn't follow your devices: what it read for an
   *  earlier one would go stale. */
  there?: readonly Lane[];
  /** The sessions your other Macs say worked on each PR (the devices view's `prSessions`), while
   *  the session shown is on one of them: its header lists the PRs its own Mac says it worked on
   *  (lanes.ts `sessionPrs`). */
  prsElsewhere?: PrSessionsElsewhere;
  /** `[debug] perf_log`, as the board says while the card is up: a kept or side window, which no
   *  open tells it to, times its keys by it (Peek.tsx). */
  perfLog: boolean;
  /** The board's projects (with cached org avatars), for ProjectIcons in peek and kept windows. */
  projects?: ProjectSummary[];
}

/** The session `told` of, kept up with the board while it's `shown`: the windows that show one
 *  don't get the board otherwise, so it's asked for as the card shows and then taken from the
 *  pushes that come while it's up. One on another device is kept up the same way from what your
 *  devices say (useDevices.ts); the board still says the theme, the zoom and what's around it
 *  here. What a push says counts only for the telling it came under: told of a session again, the
 *  window shows it as told, which is newer. */
export function useLiveSession(told: Told | null, shown: boolean): LiveSession {
  const [live, setLive] = useState<{ under: Told; lane: Lane; session: Session; theme: Theme; zoom: number | null } | null>(null);
  const [there, setThere] = useState<{ under: Told; lane: Lane; session: Session } | null>(null);
  // The board as it came last, which the changes shown ahead of the engine settle by.
  const [engine, setEngine] = useState<Board | null>(null);
  // The theme and zoom as the latest push says, for one the board doesn't list (another device's).
  const [look, setLook] = useState<{ theme: Theme; zoom: number | null } | null>(null);
  const [own, setBoard] = useState<CardBoard | null>(null);
  // The schedules and the bots for what waits for the session's turn to end (WaitingRuns.tsx).
  const takeBoard = useCallback((b: Board) => setBoard((prev) => reuse(prev, { prs: b.prs, lanes: b.lanes, todos: b.todos, labels: b.labels, sides: b.sides, starting: b.starting, pinned: b.pinned, nudgeAbout: b.nudgeAbout, reviews: b.reviews, repos: b.repos, teamFiles: b.teamFiles, terminals: b.terminals, usage: b.usage, schedules: b.schedules, bots: b.bots, archivedCounts: b.archivedCounts, archivedRev: b.archivedRev })), []);
  const toldNow = useRef(told);
  toldNow.current = told;

  // One listener while a session is shown, whichever it is: going from one to the next doesn't
  // ask for the board again. The board is read as the card shows, and a read older than a push
  // that came first is dropped (followBoard.ts).
  const key = told?.session.key ?? null;
  const up = shown && key !== null;
  const elsewhere = key !== null && shortOf(key) !== null;
  const following = useRef<Following | null>(null);
  useEffect(() => {
    if (!up) return;
    // The board's pushes come while the card is up, so one that didn't read comes with the next.
    const f = followBoard((b, how) => {
      setEngine(b);
      if (how === 'push') {
        const under = toldNow.current;
        const home = under && homeOf(b.lanes, under.session.key);
        if (under && home) setLive({ under, ...home, theme: b.theme, zoom: b.zoom ?? null });
      }
      setLook((prev) => (prev?.theme === b.theme && prev.zoom === (b.zoom ?? null) ? prev : { theme: b.theme, zoom: b.zoom ?? null }));
      takeBoard(b);
    });
    following.current = f;
    return () => {
      f.off();
      following.current = null;
    };
  }, [up, takeBoard]);

  // Another device's session, from what your devices say: read as the card shows, then each push,
  // which counts for the telling it came under as the board's do. The latest view says its device
  // for whichever of theirs is shown.
  const devices = useDevices(up && elsewhere);
  useEffect(() => {
    const under = toldNow.current;
    const home = devices && under && homeOf(devices.lanes, under.session.key);
    if (under && home) setThere({ under, ...home });
  }, [devices]);
  useObserve(engine, devices, up);
  // Its bot is on its device too, where it's a bot's: what that's at and asks you.
  const theirs = elsewhere ? devices?.bots : undefined;
  const board = useMemo(() => own && withBots(own, theirs ?? []), [own, theirs]);
  // What moves the caret in the card's box, while the perf log is on (typingTrace.ts): from the
  // board as it comes, so a kept or side window traces too, and the setting changing while the
  // card is up turns it on or off.
  const perfLog = up && (engine?.perfLog ?? false);
  useTypingTrace(perfLog);

  const ahead = useAhead();
  const now = live && live.under === told ? live : null;
  const nowThere = there && there.under === told ? there : null;
  const engineLane = nowThere?.lane ?? now?.lane ?? told?.lane ?? null;
  const lane = useMemo(() => (engineLane ? lanesAhead([engineLane], ahead)[0] : null), [engineLane, ahead]);
  const session = lane?.sessions.find((s) => s.key === key) ?? nowThere?.session ?? now?.session ?? told?.session ?? null;
  const needBoard = useCallback(() => {
    const failed = () => setBoard((prev) => prev ?? { prs: [], lanes: [], todos: [] });
    // While it follows the board, by the same rule as its first read.
    if (following.current) following.current.read(failed);
    else void getBoard().then(takeBoard, failed);
  }, [takeBoard]);
  return { lane, session, theme: now?.theme ?? (elsewhere ? look?.theme : null) ?? null, zoom: now?.zoom ?? (elsewhere ? look?.zoom : null) ?? null, showKeys: engine?.showKeys ?? true, tools: engine?.tools ?? 'folded', board, device: elsewhere && key ? deviceOf(devices, key) : null, needBoard, there: elsewhere ? devices?.lanes : undefined, prsElsewhere: elsewhere ? prSessionsOf(devices) : undefined, perfLog, projects: engine?.projects };
}

/** ⌘= ⌘- ⌘0 on a card in a window that floats: they zoom every window, as in the board's, and
 *  the card says where it got to. True when it took the key. */
export function zoomKey(e: KeyboardEvent, report: Report): boolean {
  const step = zoomStep(e);
  // A window with the board zooms its whole page itself (mainKeys.ts), a card in it too (Queue's).
  if (!step || showsBoard()) return false;
  e.preventDefault();
  zoomWindows(step).then(
    (percent) => report.info(`Zoomed to ${percent}%.`),
    (err: unknown) => report.error(errorText(err)),
  );
  return true;
}

/** ⌘R on a card in a window that floats: what it shows is read again, as in the board's windows
 *  (`reloadCard`). True when it took the key. */
export function reloadKey(e: KeyboardEvent, report: Report): boolean {
  if (!reloadPressed(e) || showsBoard()) return false;
  e.preventDefault();
  reloadCard(report);
  return true;
}

/** Reads again what a window that floats shows, which has no usage to read, and says so. */
export function reloadCard(report: Report): void {
  reloadWindow({ usage: false });
  report.info('Reloading…');
}

export interface LivePr {
  /** The PR as the board has it now, else as the window was told of it; null until told. */
  pr: PrItem | null;
  /** The board's worktrees, once a board came, else the ones the PR was told with: where it's
   *  checked out and where its sessions are listed, and where a review of it can start. */
  lanes: Lane[];
  usage: Usage[];
  apps: Board['apps'] | null;
  board: CardBoard | null;
  /** The board no longer lists it. */
  gone: boolean;
  needBoard: () => void;
}

/** The PR `key`, kept up with the board while it's `shown`: asked for as the card shows (`prAt`),
 *  then taken from the pushes that come while it's up. */
export function useLivePr(key: string | null, shown: boolean): LivePr {
  const [told, setTold] = useState<{ key: string; pr: PrItem | null; lanes: Lane[]; apps: Board['apps'] | null } | null>(null);
  const [now, setNow] = useState<{ board: CardBoard; lanes: Lane[]; usage: Usage[]; apps: Board['apps'] } | null>(null);
  const take = useCallback((b: Board) => {
    setNow((prev) => ({ board: reuse<CardBoard>(prev?.board ?? { prs: [], lanes: [], todos: [] }, { prs: b.prs, lanes: b.lanes, todos: b.todos, labels: b.labels, sides: b.sides, pinned: b.pinned, nudgeAbout: b.nudgeAbout, reviews: b.reviews, repos: b.repos, teamFiles: b.teamFiles, usage: b.usage, schedules: b.schedules, bots: b.bots, archivedCounts: b.archivedCounts, archivedRev: b.archivedRev }), lanes: b.lanes, usage: b.usage, apps: b.apps }));
  }, []);

  useEffect(() => {
    if (key === null) return;
    let over = false;
    prAt(key).then(
      (at) => {
        if (!over) setTold(at ? { key, pr: at.pr, lanes: at.lanes, apps: at.apps } : { key, pr: null, lanes: [], apps: null });
      },
      () => {
        if (!over) setTold({ key, pr: null, lanes: [], apps: null });
      },
    );
    return () => {
      over = true;
    };
  }, [key]);

  const up = shown && key !== null;
  const following = useRef<Following | null>(null);
  useEffect(() => {
    if (!up) return;
    // A read that didn't come back is made up for by the next push.
    const f = followBoard((b, how) => {
      if (how === 'push') observe(boardView(b.generatedAt, [b.lanes]));
      take(b);
    });
    following.current = f;
    return () => {
      f.off();
      following.current = null;
    };
  }, [up, take]);

  // One that didn't read comes with the next push while the card is up.
  const needBoard = useCallback(() => (following.current ? following.current.read() : void getBoard().then(take, () => {})), [take]);
  const known = told && told.key === key ? told : null;
  const onBoardNow = key !== null && now ? (now.board.prs.find((p) => p.key === key) ?? null) : null;
  const pr = onBoardNow ?? known?.pr ?? null;
  // Gone once the window was told there's no such PR, or a board that came since doesn't list it.
  const gone = known !== null && known.pr === null ? true : known !== null && now !== null && onBoardNow === null;
  return { pr, lanes: now?.lanes ?? known?.lanes ?? [], usage: now?.usage ?? [], apps: now?.apps ?? known?.apps ?? null, board: now?.board ?? null, gone, needBoard };
}

export interface CardHost {
  /** What comes of an open or a menu's action is said on the bar, by the pill of the session
   *  shown, since the card may be gone by then. */
  report: Report;
  /** Opens one of a worktree's targets where it lives (open.ts), putting the card away. */
  open: (lane: Lane, target: string) => void;
  /** Each shows in the main window, and the card goes away. */
  showSession: (lane: Lane, session: Session) => void;
  showPr: (pr: PrItem, tab?: PrTab | null) => void;
  showLane: (lane: Lane) => void;
  showTodo: (todo: Todo) => void;
}

/** What the card of the session `sessionKey` does for what's around it, in a window that puts
 *  itself `away` as you go to the main window or to where a session lives. It also answers for
 *  the PR links in the conversation (PrLink.tsx): a click on one shows the PR as a click on its
 *  chip does (`followPr`, in the window's own place for it), a PR's card shows its sessions in
 *  the main window, and their menus are their own; and for the links to a session or a todo
 *  (SessionLink.tsx), which show in the main window too. What goes wrong is said on the bar, by
 *  the pill, or in the window the card opened `beside` as a toast. */
export function useCardHost({ sessionKey, anchor, beside, live, apps, terminal, away, followPr }: { sessionKey: string | null; /** The pill the bar says things by, where the card isn't a session's (the reviews pill). */ anchor?: string; /** The board window the peek opened beside, by its label (PeekOpen `beside`). */ beside?: string | null; live: Pick<LiveSession, 'board' | 'needBoard' | 'there'> & { device?: DeviceView | null }; apps: Board['apps'] | undefined; terminal: string; away: () => void; followPr?: (pr: PrItem, tab: PrTab | null) => void }): CardHost {
  const onDesktop = menus.useDesktopPins();
  const icons = useEditorIcons(apps);
  const by = anchor ?? sessionKey;
  const say = (message: string, tone: 'error' | 'info') => {
    if (beside) void windowToast(beside, { text: message, wrong: tone === 'error' });
    else if (by) void barNote({ key: by, message, tone });
  };
  const report: Report = {
    error: (message) => say(message, 'error'),
    info: (message) => say(message, 'info'),
  };
  const showSession = (l: Lane, s: Session) => {
    away();
    void showMain({ kind: 'session', laneId: l.id, key: s.key });
  };
  const showPr = (pr: PrItem, tab?: PrTab | null) => {
    away();
    void showMain({ kind: 'pr', key: pr.key, tab: tab ?? undefined });
  };
  const showLane = (l: Lane) => {
    away();
    void showMain({ kind: 'worktree', laneId: l.id });
  };
  const showTodo = (t: Todo) => {
    away();
    void showMain({ kind: 'todo', id: t.id });
  };
  const showSchedule = (s: { id: string }) => {
    away();
    void showMain({ kind: 'schedule', id: s.id });
  };
  const showBot = (b: { id: string }) => {
    away();
    void showMain({ kind: 'bot', id: b.id });
  };
  const open = (l: Lane, target: string) => openWhere(where(l, target), { report, from: 'panel', before: away });
  usePrLinks(live.board?.prs, live.board?.lanes, {
    report,
    showPr,
    followPr,
    showSession,
    showTodo,
    showSchedule,
    showBot,
    openSession: (l, s) => open(l, s.openTarget),
    sessionMenu: (l, s) => {
      const can: menus.SessionCan = { report, open, terminal, reveal: () => showSession(l, s), editors: apps ? { apps, icons } : undefined, desktop: onDesktop, left: away, labels: live.board?.labels } satisfies menus.CanIn<'link'>;
      void showContextMenu(menus.sessionMenu(l, s, can)).catch((e: unknown) => report.error(errorText(e)));
    },
    prMenu: (url, pr) => {
      const spec = menus.prMenu(pr ?? { url, number: prRefOf(url)?.number ?? 0 }, { report, reveal: pr ? () => showPr(pr) : undefined, lanes: live.board?.lanes });
      void showContextMenu(spec).catch((e: unknown) => report.error(errorText(e)));
    },
    needBoard: live.needBoard,
  }, live.board, live.there, live.device ? [live.device] : undefined);
  return { report, open, showSession, showPr, showLane, showTodo };
}
